//! Deep facts: the same per-file record the one-pass lexer writes, read off the
//! CST instead of off a token stream.
//!
//! ```text
//! &[u8] + Cst -> walk -> Facts { tag, lines, imports, symbols, vars }
//! ```
//!
//! The record is `crate::facts::Facts`, the one `pipeline` caches and `resolve`
//! reads; nothing here invents a second schema. The lexer path (`crate::parser`)
//! talks in statements and guesses where a block ends; this path knows the tree,
//! so nesting, qualified names and call arguments are facts, not inference.
//!
//! What is a definition, a call or an import is per language and written down as
//! data (`PY_DEFS`, `JS_DEFS`, `RS_DEFS`, `GO_DEFS`, `JAVA_DEFS`, ...), selected
//! by [`kinds`]; the walk itself is language neutral. Python, JavaScript,
//! TypeScript, TSX, Rust, Go, Java, C, C++, C#, Kotlin, Scala and Swift have
//! tables, and Rust's and the C family's walk arms live in their own regions
//! below. The C-family languages share one walk and one reader: what differs
//! between C, C++, Java, C#, Go, Kotlin, Scala and Swift is the node table
//! (`C_DEFS`, `CPP_DEFS`, `JAVA_DEFS`, `CS_DEFS`, `GO_DEFS`, `KT_DEFS`,
//! `SC_DEFS`, `SW_DEFS` and its call/import list), never a copy of the reader.
//! JSON has empty tables
//! on purpose: a data file's only fact is the module symbol, so [`lang_for`]
//! answers `None` for it and the lexer path is kept. C and C++ also answer
//! `None` from `lang_for`: their tables feed `tests/facts_c_cpp.rs` and the
//! `--compare` audit, but the differential gate does not yet prefer the CST
//! record for enough real files. C#, Kotlin, Scala and Swift are force-only for
//! the same reason, and they answer `--deep` so the C-family claim is testable;
//! the other grammars fall back to the module symbol until their table is
//! written.
//!
//! Requires the `deep` and `parser` features: the Cst comes from
//! `deep_integration`, which names the runtime's kind table, and the runtime
//! (`src/deep`) is what the `parser` feature compiles.

mod c_family;
mod awk;
mod bash;
mod c;
mod clojure;
mod cobol;
mod cpp;
mod crystal;
mod csharp;
mod d;
mod dart;
mod elixir;
mod elm;
mod erlang;
mod fortran;
#[allow(dead_code)]
mod fortran_reader;
mod fsharp;
mod groovy;
mod haskell;
mod javascript;
mod julia;
mod kotlin;
mod lua;
mod matlab;
mod nim;
mod objc;
mod ocaml;
mod pascal;
mod perl;
mod php;
mod powershell;
mod python;
mod r;
mod ruby;
mod scala;
mod shell;
mod solidity;
mod sql;
mod swift;
mod tcl;
mod typescript;
mod vbnet;
mod zig;
mod go;
mod java;
mod rust;
#[cfg(feature = "coroner-facts")]
mod coroner;

use crate::deep::syntax::Language;
use crate::deep_integration::{Cst, Lang, Node, NONE};
use crate::facts::{Attr, Call, Facts, Import, Symbol, ATTR_DELETE, ATTR_READ, ATTR_WRITE, IMPORT_MODULE, IMPORT_STAR, KIND_CLASS, KIND_FUNCTION, KIND_MODULE, VIS_PRIVATE, VIS_PUBLIC};
use crate::json::push_string;

// ---------------------------------------------------------------------------
// The per-language node kinds.
// ---------------------------------------------------------------------------

/// How a qualified name is built for each construct: the name of a definition,
/// the receiver of the dot, and the table of nodes that mean something.
///
/// The kinds are the grammar's own names (`Language::name`), so a grammar that
/// renames a rule breaks this table loudly in the differential test rather than
/// silently emitting nothing.
struct Kinds {
    definitions: &'static [Def],
    calls: &'static [&'static str],
    imports: &'static [&'static str],
    /// Tokens the lexer spells as keywords whatever the context, but which are
    /// names where a name is read. Python's soft keywords are context free in
    /// this grammar, so `match.group(1)` carries the `match` kind, not
    /// `identifier`; the mapping reads the leaf's text as the name it is.
    soft: &'static [&'static str],
    /// Which family's declaration shape the grammar writes. They differ in
    /// where a name sits and how a statement is spelled, and nothing else.
    family: Family,
}

/// How a grammar spells its statements. `Plain` is every language whose
/// declarations this file has no table for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Family {
    Plain,
    Js,
    Rust,
    Go,
    Java,
}

/// One definition node kind: where its name sits, where its parameters sit and
/// whether it owns a body (a class or a function).
struct Def {
    kind: &'static str,
    /// The children that may carry the name, in order. Empty means the name
    /// comes from the parent (a function expression bound to a variable).
    name: &'static [&'static str],
    /// The child holding the parameter list, if the header has one.
    params: Option<&'static str>,
    /// Which occurrence of `params` is the list: Go puts a method's receiver
    /// first (`func (c *Cache) Get(key K)`), so its own list is the second.
    params_nth: u8,
    /// The name is the last child of a `name` kind rather than the first. Java
    /// writes the return type first: `Item find(int id)`.
    name_last: bool,
    /// The owner is the receiver's type, read off the first parameter list
    /// (Go's method receiver).
    receiver: bool,
    /// `true` for a container whose members take its name as an owner.
    container: bool,
}

const PY_DEFS: &[Def] = &[
    Def { kind: "class_definition", name: &["identifier", "match", "case", "type"], params: Some("argument_list"), params_nth: 0, name_last: false, receiver: false, container: true },
    Def { kind: "function_definition", name: &["identifier", "match", "case", "type"], params: Some("parameters"), params_nth: 0, name_last: false, receiver: false, container: false },
];

/// JavaScript's declarations. Nothing in this table is a TypeScript-only
/// construct: `interface`, `enum` and `type` are names in a `.js` file, and a
/// reader that treated them as declarations would invent symbols the CST does
/// not have. They live in [`TS_ONLY_DEFS`], and the assertion below keeps the
/// two tables from ever meeting.
const JS_DEFS: &[Def] = &[
    Def { kind: "class_declaration", name: &["identifier"], params: Some("class_heritage"), params_nth: 0, name_last: false, receiver: false, container: true },
    Def { kind: "class", name: &["identifier"], params: Some("class_heritage"), params_nth: 0, name_last: false, receiver: false, container: true },
    Def { kind: "function_declaration", name: &["identifier"], params: Some("formal_parameters"), params_nth: 0, name_last: false, receiver: false, container: false },
    Def { kind: "generator_function_declaration", name: &["identifier"], params: Some("formal_parameters"), params_nth: 0, name_last: false, receiver: false, container: false },
    Def { kind: "method_definition", name: &["property_identifier", "identifier"], params: Some("formal_parameters"), params_nth: 0, name_last: false, receiver: false, container: false },
    Def { kind: "function_expression", name: &["identifier"], params: Some("formal_parameters"), params_nth: 0, name_last: false, receiver: false, container: false },
    Def { kind: "arrow_function", name: &[], params: Some("formal_parameters"), params_nth: 0, name_last: false, receiver: false, container: false },
];

/// The declarations only TypeScript has: an interface, an enum and a type
/// alias. `export type Check = (a: number) => boolean;` declares a named type
/// and the one-pass lexer opens a symbol for it, which is why TypeScript reads
/// this table and JavaScript does not.
const TS_ONLY_DEFS: &[Def] = &[
    Def { kind: "interface_declaration", name: &["type_identifier", "identifier"], params: None, params_nth: 0, name_last: false, receiver: false, container: true },
    Def { kind: "enum_declaration", name: &["identifier", "type_identifier"], params: None, params_nth: 0, name_last: false, receiver: false, container: true },
    Def { kind: "type_alias_declaration", name: &["type_identifier", "identifier"], params: None, params_nth: 0, name_last: false, receiver: false, container: false },
    // `namespace N { export function f() {} }`: the namespace is a container,
    // so its members are owned by N and `N.f()` has something to resolve to.
    Def { kind: "internal_module", name: &["identifier", "nested_identifier"], params: None, params_nth: 0, name_last: false, receiver: false, container: true },
];

/// TypeScript's declarations: JavaScript's, then the constructs only it has.
const TS_DEFS: &[Def] = &[
    Def { kind: "class_declaration", name: &["identifier"], params: Some("class_heritage"), params_nth: 0, name_last: false, receiver: false, container: true },
    Def { kind: "class", name: &["identifier"], params: Some("class_heritage"), params_nth: 0, name_last: false, receiver: false, container: true },
    Def { kind: "interface_declaration", name: &["type_identifier", "identifier"], params: None, params_nth: 0, name_last: false, receiver: false, container: true },
    Def { kind: "enum_declaration", name: &["identifier", "type_identifier"], params: None, params_nth: 0, name_last: false, receiver: false, container: true },
    Def { kind: "type_alias_declaration", name: &["type_identifier", "identifier"], params: None, params_nth: 0, name_last: false, receiver: false, container: false },
    Def { kind: "internal_module", name: &["identifier", "nested_identifier"], params: None, params_nth: 0, name_last: false, receiver: false, container: true },
    Def { kind: "function_declaration", name: &["identifier"], params: Some("formal_parameters"), params_nth: 0, name_last: false, receiver: false, container: false },
    Def { kind: "generator_function_declaration", name: &["identifier"], params: Some("formal_parameters"), params_nth: 0, name_last: false, receiver: false, container: false },
    Def { kind: "method_definition", name: &["property_identifier", "identifier"], params: Some("formal_parameters"), params_nth: 0, name_last: false, receiver: false, container: false },
    Def { kind: "function_expression", name: &["identifier"], params: Some("formal_parameters"), params_nth: 0, name_last: false, receiver: false, container: false },
    Def { kind: "arrow_function", name: &[], params: Some("formal_parameters"), params_nth: 0, name_last: false, receiver: false, container: false },
];

/// Byte equality, so the disjointness check runs in a `const` context where
/// `str` comparison is not available.
const fn same_name(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    let mut at = 0;
    while at < a.len() {
        if a[at] != b[at] {
            return false;
        }
        at += 1;
    }
    true
}

/// Whether any declaration kind appears in both tables.
const fn defs_overlap(a: &[Def], b: &[Def]) -> bool {
    let mut i = 0;
    while i < a.len() {
        let mut j = 0;
        while j < b.len() {
            if same_name(a[i].kind, b[j].kind) {
                return true;
            }
            j += 1;
        }
        i += 1;
    }
    false
}

/// The build-time guarantee: a TypeScript-only declaration kind in JavaScript's
/// table would be read as a JS definition, and the JS reader would name a
/// construct only TypeScript has. Adding one to `JS_DEFS` fails the build here.
const _: () = assert!(
    !defs_overlap(JS_DEFS, TS_ONLY_DEFS),
    "a TypeScript-only kind is in JavaScript's definition table"
);

/// Go has no class declaration: a `struct` or `interface` is a type, and the
/// lexer keeps it as a statement. A `func` with a receiver list is a method, and
/// its owner is the receiver's type.
const GO_DEFS: &[Def] = &[
    Def { kind: "function_declaration", name: &["identifier"], params: Some("parameter_list"), params_nth: 0, name_last: false, receiver: false, container: false },
    Def { kind: "method_declaration", name: &["identifier"], params: Some("parameter_list"), params_nth: 1, name_last: false, receiver: true, container: false },
];

/// Java's `class`, `interface`, `enum`, `record` and `@interface` are the
/// containers the lexer opens a class frame for; a method's name is the last
/// identifier in its header, because the return type comes first.
const JAVA_DEFS: &[Def] = &[
    Def { kind: "class_declaration", name: &["identifier"], params: None, params_nth: 0, name_last: false, receiver: false, container: true },
    Def { kind: "interface_declaration", name: &["identifier"], params: None, params_nth: 0, name_last: false, receiver: false, container: true },
    Def { kind: "enum_declaration", name: &["identifier"], params: None, params_nth: 0, name_last: false, receiver: false, container: true },
    Def { kind: "record_declaration", name: &["identifier"], params: None, params_nth: 0, name_last: false, receiver: false, container: true },
    Def { kind: "annotation_type_declaration", name: &["identifier"], params: None, params_nth: 0, name_last: false, receiver: false, container: true },
    Def { kind: "method_declaration", name: &["identifier"], params: Some("formal_parameters"), params_nth: 0, name_last: true, receiver: false, container: false },
    Def { kind: "constructor_declaration", name: &["identifier"], params: Some("formal_parameters"), params_nth: 0, name_last: false, receiver: false, container: false },
];

const PY_CALLS: &[&str] = &["call"];
const JS_CALLS: &[&str] = &["call_expression", "new_expression"];
const PY_IMPORTS: &[&str] = &["import_statement", "import_from_statement"];
const JS_IMPORTS: &[&str] = &["import_statement", "export_statement"];
/// C#, Kotlin, Scala and Swift: one reader (this walk), one table each. The
/// declarations differ only in the node kinds and where the name sits.
const CS_DEFS: &[Def] = &[
    Def { kind: "class_declaration", name: &["identifier"], params: None, params_nth: 0, name_last: false, receiver: false, container: true },
    Def { kind: "struct_declaration", name: &["identifier"], params: None, params_nth: 0, name_last: false, receiver: false, container: true },
    Def { kind: "interface_declaration", name: &["identifier"], params: None, params_nth: 0, name_last: false, receiver: false, container: true },
    Def { kind: "enum_declaration", name: &["identifier"], params: None, params_nth: 0, name_last: false, receiver: false, container: true },
    Def { kind: "record_declaration", name: &["identifier"], params: None, params_nth: 0, name_last: false, receiver: false, container: true },
    Def { kind: "method_declaration", name: &["identifier"], params: Some("formal_parameters"), params_nth: 0, name_last: true, receiver: false, container: false },
    Def { kind: "constructor_declaration", name: &["identifier"], params: Some("formal_parameters"), params_nth: 0, name_last: false, receiver: false, container: false },
    Def { kind: "delegate_declaration", name: &["identifier"], params: Some("formal_parameters"), params_nth: 0, name_last: false, receiver: false, container: false },
    Def { kind: "local_function_statement", name: &["identifier"], params: Some("formal_parameters"), params_nth: 0, name_last: false, receiver: false, container: false },
];
const CS_CALLS: &[&str] = &[
    "invocation_expression",
    "object_creation_expression",
    "object_creation",
    "conditional_invocation",
];
const CS_IMPORTS: &[&str] = &["using_directive"];
/// C#'s contextual keywords: `value` is the implicit parameter of a property
/// or event accessor and an ordinary name everywhere else, so treating it as
/// layout dropped `value` from every `set` guard and assignment.
// `value` and `remove` are C# contextual keywords that also name parameters and locals.
const CS_SOFT: &[&str] = &["value", "remove"];

/// Java's contextual keywords: `module`, `open`, `requires`, `exports`,
/// `opens`, `to`, `uses`, `provides`, `with` and `transitive` are keywords only
/// inside a `module-info.java` directive, and `record`, `yield`, `sealed`,
/// `permits` and `when` only where a declaration or a statement claims them.
/// Everywhere else the grammar's `_name` rule accepts them and the lexer reads
/// them as names; without this list a leaf whose kind is its own spelling was
/// layout, so `swap(array, from, to)` lost its third argument and `to = x`
/// lost its target (53 rows in the java dump).
const JAVA_SOFT: &[&str] = &[
    "exports", "module", "open", "opens", "permits", "provides", "record", "requires", "sealed", "to",
    "transitive", "uses", "when", "with", "yield",
];

const SC_DEFS: &[Def] = &[
    Def { kind: "class_definition", name: &["identifier"], params: None, params_nth: 0, name_last: false, receiver: false, container: true },
    Def { kind: "trait_definition", name: &["identifier"], params: None, params_nth: 0, name_last: false, receiver: false, container: true },
    Def { kind: "object_definition", name: &["identifier"], params: None, params_nth: 0, name_last: false, receiver: false, container: true },
    Def { kind: "def_definition", name: &["identifier"], params: Some("parameter_clause"), params_nth: 0, name_last: false, receiver: false, container: false },
];
const SC_CALLS: &[&str] = &["call", "call_expression", "new_expression"];
const SC_IMPORTS: &[&str] = &["import_declaration"];

/// Erlang functions: every clause of a function shares one `function_definition`
/// and its name is the atom inside the head. The language had no table at all,
/// so the walk returned a record with nothing in it.
const ERL_DEFS: &[Def] = &[Def {
    kind: "function_definition",
    name: &["function_head"],
    params: Some("parameter_group"),
    params_nth: 0,
    name_last: false,
    receiver: false,
    container: false,
}];
/// `f(x)` and `mod:f(x)`: the grammar keeps the remote form as its own node.
const ERL_CALLS: &[&str] = &["call", "remote_call"];

const SW_DEFS: &[Def] = &[
    Def { kind: "class_declaration", name: &["identifier"], params: None, params_nth: 0, name_last: false, receiver: false, container: true },
    Def { kind: "struct_declaration", name: &["identifier"], params: None, params_nth: 0, name_last: false, receiver: false, container: true },
    Def { kind: "enum_declaration", name: &["identifier"], params: None, params_nth: 0, name_last: false, receiver: false, container: true },
    Def { kind: "protocol_declaration", name: &["identifier"], params: None, params_nth: 0, name_last: false, receiver: false, container: true },
    Def { kind: "extension_declaration", name: &["identifier"], params: None, params_nth: 0, name_last: false, receiver: false, container: true },
    Def { kind: "function_declaration", name: &["identifier", "set"], params: Some("parameter_clause"), params_nth: 0, name_last: false, receiver: false, container: false },
];
const SW_CALLS: &[&str] = &["call_expression"];
const SW_IMPORTS: &[&str] = &["import_declaration"];

const GO_IMPORTS: &[&str] = &["import_declaration"];
const JAVA_IMPORTS: &[&str] = &["import_declaration"];

// -- Rust and JSON (L3). Tables and walk arms live together below so a field
// -- adding another language touches one region, not this one.

/// Rust declarations the lexer files as symbols. `impl` is not here: its name
/// is the type it implements, not a child kind, so [`Walker::rust_impl`] reads
/// it. A trait's methods take the trait as their owner, which is why a trait is
/// a container and a struct (no methods of its own in the grammar) is too.
const RS_DEFS: &[Def] = &[
    Def { kind: "struct_item", name: &["type_identifier", "identifier"], params: None, params_nth: 0, name_last: false, receiver: false, container: true },
    Def { kind: "enum_item", name: &["type_identifier", "identifier"], params: None, params_nth: 0, name_last: false, receiver: false, container: true },
    Def { kind: "union_item", name: &["type_identifier", "identifier"], params: None, params_nth: 0, name_last: false, receiver: false, container: true },
    Def { kind: "trait_item", name: &["type_identifier", "identifier"], params: None, params_nth: 0, name_last: false, receiver: false, container: true },
    Def { kind: "mod_item", name: &["identifier"], params: None, params_nth: 0, name_last: false, receiver: false, container: true },
    Def { kind: "function_item", name: &["identifier", "default", "raw", "auto", "safe", "union", "macro_rules"], params: Some("parameters"), params_nth: 0, name_last: false, receiver: false, container: false },
];

/// Rust calls. A macro invocation is not a call to the lexer — `assert_eq!(a)`
/// is a merge of names — so it is read by [`Walker::rust_form`], not here.
const RS_CALLS: &[&str] = &["call_expression"];

/// Rust imports: `use` declarations. `mod` is a declaration, not an import.
const RS_IMPORTS: &[&str] = &["use_declaration"];

/// JSON is data: no definitions, no calls, no imports. The tables are empty on
/// purpose and [`lang_for`] does not answer for `JSON`; the record is the
/// module symbol, which is what a data file can honestly say.
const JSON_DEFS: &[Def] = &[];
const JSON_CALLS: &[&str] = &[];
const JSON_IMPORTS: &[&str] = &[];

// -- C and C++ (L4). The name of a C definition is inside its declarator, so
// -- [`Walker::c_function`] reads it; these tables say which nodes are
// -- definitions at all, and which nodes are calls and imports.

/// C definitions the lexer files as symbols: a function with a body, in each
/// of the shapes the grammar needs for a declared or macro-supplied return
/// type. A prototype is not here — it has no body and the lexer opens nothing.
const C_DEFS: &[Def] = &[
    Def { kind: "function_definition", name: &[], params: Some("parameter_list"), params_nth: 0, name_last: false, receiver: false, container: false },
    Def { kind: "user_function_definition", name: &[], params: Some("parameter_list"), params_nth: 0, name_last: false, receiver: false, container: false },
    Def { kind: "bare_user_function_definition", name: &[], params: Some("parameter_list"), params_nth: 0, name_last: false, receiver: false, container: false },
    Def { kind: "implicit_function", name: &[], params: Some("parameter_list"), params_nth: 0, name_last: false, receiver: false, container: false },
];

/// C calls: one call expression, with a name, a `->`/`.` member or an index as
/// its callee; the walking of the callee is [`Walker::c_callee`].
const C_CALLS: &[&str] = &["call_expression"];

/// C imports: the preprocessor is trivia, so the only import node that could
/// exist never does. The table names the token the grammar calls it, and
/// [`Walker::c_includes`] reads the directive lines from the source.
const C_IMPORTS: &[&str] = &["preprocessor"];

/// C++ definitions: C's, plus the class, namespace, constructor, destructor and
/// out-of-line method forms. `template_declaration` is not here: it wraps the
/// item it declares, and the wrapped node opens the symbol.
const CPP_DEFS: &[Def] = &[
    Def { kind: "function_definition", name: &[], params: Some("parameter_list"), params_nth: 0, name_last: false, receiver: false, container: false },
    Def { kind: "plain_user_function", name: &[], params: Some("parameter_list"), params_nth: 0, name_last: false, receiver: false, container: false },
    Def { kind: "specified_user_function", name: &[], params: Some("parameter_list"), params_nth: 0, name_last: false, receiver: false, container: false },
    Def { kind: "scoped_user_function", name: &[], params: Some("parameter_list"), params_nth: 0, name_last: false, receiver: false, container: false },
    Def { kind: "scoped_member_definition", name: &[], params: Some("parameter_list"), params_nth: 0, name_last: false, receiver: false, container: false },
    Def { kind: "scoped_destructor_definition", name: &[], params: Some("parameter_list"), params_nth: 0, name_last: false, receiver: false, container: false },
    Def { kind: "constructor_definition", name: &["identifier"], params: Some("parameter_list"), params_nth: 0, name_last: false, receiver: false, container: false },
    Def { kind: "destructor_definition", name: &["identifier"], params: Some("parameter_list"), params_nth: 0, name_last: false, receiver: false, container: false },
    Def { kind: "class_specifier", name: &["identifier"], params: None, params_nth: 0, name_last: false, receiver: false, container: true },
    Def { kind: "namespace_definition", name: &["identifier"], params: None, params_nth: 0, name_last: false, receiver: false, container: true },
];

/// C++ calls. `new` is a call to the type it constructs, which is what the
/// lexer reads after the `new` keyword.
const CPP_CALLS: &[&str] = &["call_expression", "new_expression"];

/// C++ imports, as C's: `#include` is a directive line, not a node.
const CPP_IMPORTS: &[&str] = &["preprocessor"];

/// The visible declaration wrappers, each owning a declarator the plain
/// `declaration_statement` does not: a user type (`bare_user_declaration`), a
/// typedef name, a specifier-qualified one, or a C++ constructor declaration.
const C_DECLARATIONS: &[&str] = &[
    "bare_user_declaration",
    "specified_user_declaration",
    "typedef_user_declaration",
    "constructor_declaration",
];


/// Everything the walk needs to know about one language.
/// Python's soft keywords: `match x:` is a statement, `match.group` is an
/// attribute of a name, and only the position tells them apart. This grammar
/// lexes both as the keyword kind, so the mapping has to read the leaf.
const PY_SOFT: &[&str] = &["match", "case", "type", "_"];

/// JavaScript's contextual keywords. Each is an ordinary identifier in the
/// grammar unless a statement claims it, so a leaf whose kind is `from` is a
/// name (`g(from)`, `let from = 1`) and not punctuation. Reading them as layout
/// dropped every argument or binding spelled that way.
const JS_SOFT: &[&str] = &["from", "of", "get", "set", "module", "global", "type", "unique", "accessor", "namespace", "readonly"];

/// Rust's contextual keywords: each is a name everywhere but where it starts
/// its own item, and the grammar's `_name` rule accepts every one of them. The
/// lexer reads them as names, so without this the CST dropped `raw` in
/// `match raw[0]` as punctuation and lost the value it names.
const RS_SOFT: &[&str] = &["union", "default", "raw", "auto", "safe", "macro_rules"];


// -- Wave 1 language tables (Dart, Haskell, Solidity, Ruby, PHP, Lua, Crystal, F#, Tcl, R, PowerShell) --

const DART_DEFS: &[Def] = &[
    Def { kind: "class_declaration", name: &["identifier"], params: None, params_nth: 0, name_last: false, receiver: false, container: true },
    Def { kind: "mixin_declaration", name: &["identifier"], params: None, params_nth: 0, name_last: false, receiver: false, container: true },
    Def { kind: "enum_declaration", name: &["identifier"], params: None, params_nth: 0, name_last: false, receiver: false, container: true },
    Def { kind: "extension_declaration", name: &["identifier"], params: None, params_nth: 0, name_last: false, receiver: false, container: true },
    Def { kind: "function_declaration", name: &["identifier"], params: Some("parameter_list"), params_nth: 0, name_last: true, receiver: false, container: false },
];
const DART_CALLS: &[&str] = &["call", "const_object_expression"];
const DART_IMPORTS: &[&str] = &["import_directive"];

const HS_DEFS: &[Def] = &[
    Def { kind: "data_declaration", name: &["constructor"], params: None, params_nth: 0, name_last: false, receiver: false, container: true },
    Def { kind: "newtype_declaration", name: &["constructor"], params: None, params_nth: 0, name_last: false, receiver: false, container: true },
    Def { kind: "type_declaration", name: &["constructor"], params: None, params_nth: 0, name_last: false, receiver: false, container: true },
    Def { kind: "class_declaration", name: &["constructor"], params: None, params_nth: 0, name_last: false, receiver: false, container: true },
    Def { kind: "function_binding", name: &["variable"], params: None, params_nth: 0, name_last: false, receiver: false, container: false },
];
const HS_IMPORTS: &[&str] = &["import_declaration"];

const SOL_DEFS: &[Def] = &[
    Def { kind: "contract_definition", name: &["identifier"], params: None, params_nth: 0, name_last: false, receiver: false, container: true },
    Def { kind: "struct_definition", name: &["identifier"], params: None, params_nth: 0, name_last: false, receiver: false, container: true },
    Def { kind: "enum_definition", name: &["identifier"], params: None, params_nth: 0, name_last: false, receiver: false, container: true },
    Def { kind: "function_definition", name: &["identifier"], params: Some("parameter_list"), params_nth: 0, name_last: false, receiver: false, container: false },
    Def { kind: "free_function", name: &["identifier"], params: Some("parameter_list"), params_nth: 0, name_last: false, receiver: false, container: false },
    Def { kind: "constructor_definition", name: &["constructor"], params: Some("parameter_list"), params_nth: 0, name_last: false, receiver: false, container: false },
    Def { kind: "modifier_definition", name: &["identifier"], params: Some("parameter_list"), params_nth: 0, name_last: false, receiver: false, container: false },
];
const SOL_CALLS: &[&str] = &["call", "payable_call", "error_call"];
const SOL_IMPORTS: &[&str] = &["import_directive"];

const RB_DEFS: &[Def] = &[
    Def { kind: "class_definition", name: &["constant", "scope"], params: None, params_nth: 0, name_last: false, receiver: false, container: true },
    Def { kind: "module_definition", name: &["constant", "scope"], params: None, params_nth: 0, name_last: false, receiver: false, container: true },
    Def { kind: "method_definition", name: &["method_name", "identifier"], params: Some("parameters"), params_nth: 0, name_last: false, receiver: false, container: false },
];
const RB_CALLS: &[&str] = &["call", "command_call", "bare_call", "super_call", "defined_expression"];
const RB_IMPORTS: &[&str] = &["require_statement"];

const PHP_DEFS: &[Def] = &[
    Def { kind: "class_declaration", name: &["name"], params: None, params_nth: 0, name_last: false, receiver: false, container: true },
    Def { kind: "interface_declaration", name: &["name"], params: None, params_nth: 0, name_last: false, receiver: false, container: true },
    Def { kind: "trait_declaration", name: &["name"], params: None, params_nth: 0, name_last: false, receiver: false, container: true },
    Def { kind: "enum_declaration", name: &["name"], params: None, params_nth: 0, name_last: false, receiver: false, container: true },
    Def { kind: "method_declaration", name: &["name"], params: Some("formal_parameters"), params_nth: 0, name_last: false, receiver: false, container: false },
    Def { kind: "function_declaration", name: &["name"], params: Some("formal_parameters"), params_nth: 0, name_last: false, receiver: false, container: false },
    // A closure body is its own symbol to the one-pass lexer: named after the
    // variable it is assigned to, anonymous where it is an argument.
    Def { kind: "anonymous_function", name: &[], params: Some("formal_parameters"), params_nth: 0, name_last: false, receiver: false, container: false },
];
const PHP_CALLS: &[&str] = &["function_call_expression", "new_expression"];
const PHP_IMPORTS: &[&str] = &["use_declaration", "trait_use_declaration", "include_expression"];

const LUA_DEFS: &[Def] = &[
    Def { kind: "function_declaration", name: &["function_name", "identifier"], params: Some("parameters"), params_nth: 0, name_last: false, receiver: false, container: false },
    Def { kind: "local_function", name: &["identifier"], params: Some("parameters"), params_nth: 0, name_last: false, receiver: false, container: false },
    Def { kind: "function_expression", name: &[], params: Some("parameters"), params_nth: 0, name_last: false, receiver: false, container: false },
];
const LUA_CALLS: &[&str] = &["call", "method_call"];

const CR_DEFS: &[Def] = &[
    Def { kind: "class_definition", name: &["constant", "scope"], params: None, params_nth: 0, name_last: false, receiver: false, container: true },
    Def { kind: "module_definition", name: &["constant", "scope"], params: None, params_nth: 0, name_last: false, receiver: false, container: true },
    Def { kind: "struct_definition", name: &["constant", "scope"], params: None, params_nth: 0, name_last: false, receiver: false, container: true },
    Def { kind: "enum_definition", name: &["constant", "scope"], params: None, params_nth: 0, name_last: false, receiver: false, container: true },
    Def { kind: "lib_definition", name: &["constant", "scope"], params: None, params_nth: 0, name_last: false, receiver: false, container: true },
    Def { kind: "method_definition", name: &["method_name", "identifier"], params: Some("parameters"), params_nth: 0, name_last: false, receiver: false, container: false },
    Def { kind: "fun_declaration", name: &["identifier"], params: Some("parameters"), params_nth: 0, name_last: false, receiver: false, container: false },
];
const CR_CALLS: &[&str] = &["call", "command_call", "super_call"];
const CR_IMPORTS: &[&str] = &["require_statement"];

const FS_DEFS: &[Def] = &[
    Def { kind: "module_declaration", name: &["qualified_name", "identifier"], params: None, params_nth: 0, name_last: false, receiver: false, container: true },
    Def { kind: "namespace_declaration", name: &["qualified_name", "identifier"], params: None, params_nth: 0, name_last: false, receiver: false, container: true },
    Def { kind: "type_declaration", name: &["identifier"], params: None, params_nth: 0, name_last: false, receiver: false, container: true },
    Def { kind: "let_binding", name: &["binding_pattern", "identifier"], params: None, params_nth: 0, name_last: false, receiver: false, container: false },
];
const FS_CALLS: &[&str] = &["application"];
const FS_IMPORTS: &[&str] = &["open_declaration"];

const TCL_DEFS: &[Def] = &[
    Def { kind: "proc_command", name: &["word"], params: None, params_nth: 0, name_last: false, receiver: false, container: false },
];
const TCL_CALLS: &[&str] = &["call_command"];

const R_CALLS: &[&str] = &["call"];

const PS1_DEFS: &[Def] = &[
    Def { kind: "class_definition", name: &["identifier"], params: None, params_nth: 0, name_last: false, receiver: false, container: true },
    Def { kind: "enum_definition", name: &["identifier"], params: None, params_nth: 0, name_last: false, receiver: false, container: true },
    Def { kind: "function_definition", name: &["identifier"], params: Some("parameter_list"), params_nth: 0, name_last: false, receiver: false, container: false },
];
const PS1_CALLS: &[&str] = &["command_expression"];


const AWK_DEFS: &[Def] = &[
    Def { kind: "function_definition", name: &["identifier"], params: Some("parameters"), params_nth: 0, name_last: false, receiver: false, container: false },
];
const AWK_CALLS: &[&str] = &["call"];

const PAS_DEFS: &[Def] = &[
    Def { kind: "routine_declaration", name: &["identifier"], params: Some("parameters"), params_nth: 0, name_last: false, receiver: false, container: false },
];
const PAS_CALLS: &[&str] = &["call"];
const PAS_IMPORTS: &[&str] = &["uses_clause"];

const SH_DEFS: &[Def] = &[
    Def { kind: "function_definition", name: &["function_name", "word", "identifier"], params: None, params_nth: 0, name_last: false, receiver: false, container: false },
    Def { kind: "paren_function", name: &["function_name", "word", "identifier"], params: None, params_nth: 0, name_last: false, receiver: false, container: false },
];
const SH_CALLS: &[&str] = &["simple_command"];

const ZIG_DEFS: &[Def] = &[
    Def { kind: "fn_declaration", name: &["identifier"], params: Some("parameters"), params_nth: 0, name_last: false, receiver: false, container: false },
];
const ZIG_CALLS: &[&str] = &["call", "builtin_call"];

const PS1_IMPORTS: &[&str] = &["using_statement"];

const NIM_DEFS: &[Def] = &[
    Def { kind: "routine_definition", name: &["identifier", "operator_name"], params: Some("parameters"), params_nth: 0, name_last: false, receiver: false, container: false },
    Def { kind: "type_declaration", name: &["identifier"], params: None, params_nth: 0, name_last: false, receiver: false, container: true },
];
const NIM_CALLS: &[&str] = &["call", "command_call"];

const GROOVY_DEFS: &[Def] = &[
    Def { kind: "class_declaration", name: &["identifier"], params: None, params_nth: 0, name_last: false, receiver: false, container: true },
    Def { kind: "interface_declaration", name: &["identifier"], params: None, params_nth: 0, name_last: false, receiver: false, container: true },
    Def { kind: "trait_declaration", name: &["identifier"], params: None, params_nth: 0, name_last: false, receiver: false, container: true },
    Def { kind: "enum_declaration", name: &["identifier"], params: None, params_nth: 0, name_last: false, receiver: false, container: true },
    Def { kind: "definition", name: &["identifier"], params: Some("parameter_list"), params_nth: 0, name_last: true, receiver: false, container: false },
    Def { kind: "field_or_method", name: &["identifier"], params: Some("parameter_list"), params_nth: 0, name_last: true, receiver: false, container: false },
];
const GROOVY_CALLS: &[&str] = &["call", "constructor_call"];
const GROOVY_IMPORTS: &[&str] = &[];

fn kinds(lang: Lang) -> Kinds {
    match lang {
        Lang::Python => {
            Kinds { definitions: PY_DEFS, calls: PY_CALLS, imports: PY_IMPORTS, soft: PY_SOFT, family: Family::Plain }
        }
        // Objective-C keeps the C tables: `@interface` / `@implementation`
        // are the C reader's containers, and `[receiver selector]` is a
        // postfix the shared walk reads like a call.
        Lang::C | Lang::Cpp | Lang::ObjC => Kinds {
            definitions: if lang == Lang::Cpp { CPP_DEFS } else { C_DEFS },
            calls: if lang == Lang::Cpp { CPP_CALLS } else { C_CALLS },
            imports: if lang == Lang::Cpp { CPP_IMPORTS } else { C_IMPORTS },
            soft: &[],
            family: Family::Plain,
        },
        Lang::Rust => {
            Kinds { definitions: RS_DEFS, calls: RS_CALLS, imports: RS_IMPORTS, soft: RS_SOFT, family: Family::Rust }
        }
        Lang::Json => {
            Kinds { definitions: JSON_DEFS, calls: JSON_CALLS, imports: JSON_IMPORTS, soft: &[], family: Family::Plain }
        }
        Lang::JavaScript => {
            Kinds { definitions: JS_DEFS, calls: JS_CALLS, imports: JS_IMPORTS, soft: JS_SOFT, family: Family::Js }
        }
        Lang::TypeScript | Lang::Tsx => {
            Kinds { definitions: TS_DEFS, calls: JS_CALLS, imports: JS_IMPORTS, soft: JS_SOFT, family: Family::Js }
        }
        // Go and Java write their statements and their calls themselves: the
        // lexer's statement model is mirrored by `decl_value` rather than by
        // `form`, so the generic arms below are not reached.
        Lang::Go => Kinds { definitions: GO_DEFS, calls: &[], imports: GO_IMPORTS, soft: &[], family: Family::Go },
        Lang::Java => Kinds { definitions: JAVA_DEFS, calls: &[], imports: JAVA_IMPORTS, soft: JAVA_SOFT, family: Family::Java },
        Lang::CSharp => Kinds { definitions: CS_DEFS, calls: CS_CALLS, imports: CS_IMPORTS, soft: CS_SOFT, family: Family::Plain },
        Lang::Kotlin => {
            Kinds { definitions: kotlin::KT_DEFS, calls: kotlin::KT_CALLS, imports: kotlin::KT_IMPORTS, soft: kotlin::KT_SOFT, family: Family::Plain }
        }
        Lang::Scala => Kinds { definitions: SC_DEFS, calls: SC_CALLS, imports: SC_IMPORTS, soft: &[], family: Family::Plain },
        Lang::Swift => Kinds { definitions: SW_DEFS, calls: SW_CALLS, imports: SW_IMPORTS, soft: &[], family: Family::Plain },
        Lang::Erlang => {
            Kinds { definitions: ERL_DEFS, calls: ERL_CALLS, imports: &[], soft: &[], family: Family::Plain }
        }
        Lang::Dart => {
            Kinds { definitions: DART_DEFS, calls: DART_CALLS, imports: DART_IMPORTS, soft: &[], family: Family::Plain }
        }
        Lang::Haskell => {
            Kinds { definitions: HS_DEFS, calls: &[], imports: HS_IMPORTS, soft: &[], family: Family::Plain }
        }
        Lang::Solidity => {
            Kinds { definitions: SOL_DEFS, calls: SOL_CALLS, imports: SOL_IMPORTS, soft: &[], family: Family::Plain }
        }
        Lang::Ruby => {
            Kinds { definitions: RB_DEFS, calls: RB_CALLS, imports: RB_IMPORTS, soft: &[], family: Family::Plain }
        }
        Lang::Php => {
            Kinds { definitions: PHP_DEFS, calls: PHP_CALLS, imports: PHP_IMPORTS, soft: &[], family: Family::Plain }
        }
        Lang::Lua => {
            Kinds { definitions: LUA_DEFS, calls: LUA_CALLS, imports: &[], soft: &[], family: Family::Plain }
        }
        Lang::Crystal => {
            Kinds { definitions: CR_DEFS, calls: CR_CALLS, imports: CR_IMPORTS, soft: &[], family: Family::Plain }
        }
        Lang::FSharp => {
            Kinds { definitions: FS_DEFS, calls: FS_CALLS, imports: FS_IMPORTS, soft: &[], family: Family::Plain }
        }
        Lang::Tcl => {
            Kinds { definitions: TCL_DEFS, calls: TCL_CALLS, imports: &[], soft: &[], family: Family::Plain }
        }
        Lang::R => {
            Kinds { definitions: &[], calls: R_CALLS, imports: &[], soft: &[], family: Family::Plain }
        }
        Lang::PowerShell => {
            Kinds { definitions: PS1_DEFS, calls: PS1_CALLS, imports: PS1_IMPORTS, soft: &[], family: Family::Plain }
        }
        Lang::Zig => {
            Kinds { definitions: ZIG_DEFS, calls: ZIG_CALLS, imports: &[], soft: &[], family: Family::Plain }
        }
        Lang::Awk => {
            Kinds { definitions: AWK_DEFS, calls: AWK_CALLS, imports: &[], soft: &[], family: Family::Plain }
        }
        Lang::Pascal => {
            Kinds { definitions: PAS_DEFS, calls: PAS_CALLS, imports: PAS_IMPORTS, soft: &[], family: Family::Plain }
        }
        Lang::Shell => {
            Kinds { definitions: SH_DEFS, calls: SH_CALLS, imports: &[], soft: &[], family: Family::Plain }
        }
        Lang::Nim => {
            Kinds { definitions: NIM_DEFS, calls: NIM_CALLS, imports: &[], soft: &[], family: Family::Plain }
        }
        Lang::Groovy => {
            Kinds { definitions: GROOVY_DEFS, calls: GROOVY_CALLS, imports: GROOVY_IMPORTS, soft: &[], family: Family::Plain }
        }
        // The other grammars have no definition table here yet; the walk still
        // returns a record with the module symbol, which is what the caller
        // falls back on. Named so a caller can tell "no facts" from "empty file".
        _ => Kinds { definitions: &[], calls: &[], imports: &[], soft: &[], family: Family::Plain },
    }
}

/// How many declaration kinds this language's table names. Zero means the walk
/// has nothing to read for it, which is a missing table, not an empty file.
pub fn definition_kinds(lang: Lang) -> usize {
    kinds(lang).definitions.len()
}

/// The lexer's tag for a language, so both paths write the same `tag`.
fn tag(lang: Lang) -> &'static str {
    match lang {
        Lang::Json => "JSON",
        Lang::Python => "PY",
        Lang::Rust => "RS",
        Lang::JavaScript => "JS",
        Lang::TypeScript | Lang::Tsx => "TS",
        Lang::Go => "GO",
        Lang::Java => "JAVA",
        Lang::C => "C",
        Lang::Cpp => "CPP",
        Lang::CSharp => "CS",
        Lang::Kotlin => "KT",
        Lang::Scala => "SCALA",
        Lang::Swift => "SWIFT",
        Lang::ObjC => "OBJC",
        Lang::Php => "PHP",
        Lang::Ruby => "RB",
        Lang::Dart => "DART",
        Lang::Elixir => "EX",
        Lang::Haskell => "HS",
        Lang::Lua => "LUA",
        Lang::R => "R",
        Lang::Solidity => "SOL",
        Lang::Sql => "SQL",
        Lang::Shell => "SH",
        Lang::Groovy => "GROOVY",
        Lang::Julia => "JL",
        Lang::VisualBasic => "VB",
        Lang::Pascal => "PAS",
        Lang::Cobol => "COBOL",
        Lang::Nim => "NIM",
        Lang::Crystal => "CR",
        Lang::Zig => "ZIG",
        Lang::D => "D",
        Lang::FSharp => "FS",
        Lang::Ocaml => "ML",
        Lang::Elm => "ELM",
        Lang::Matlab => "M",
        Lang::Erlang => "ERL",
        Lang::Clojure => "CLJ",
        Lang::Tcl => "TCL",
        Lang::Awk => "AWK",
        Lang::Perl => "PL",
        Lang::Fortran => "F90",
        Lang::PowerShell => "PS1",
    }
}

// ---------------------------------------------------------------------------
// The walk.
// ---------------------------------------------------------------------------

/// What the walk is inside: which symbol owns new calls and events, which class
/// a member belongs to, and how this node's `end_line` is set on the way out.
struct Frame {
    node: u32,
    /// The symbol that receives calls and events written while inside this
    /// node. A class body writes onto the enclosing symbol, exactly as the
    /// lexer does: `class A: X = f()` puts that call on the module.
    symbol: usize,
    class: String,
    /// Go's method receiver's own name (`c` in `func (c *Cache) Get`). The
    /// lexer spells `c.mu` as `self.mu`, so the path builder does too.
    receiver: String,
    container: bool,
    defines: Option<usize>,
}

struct Walker<'a> {
    src: &'a [u8],
    /// Unpatched source bytes when the C# 12 primary-constructor rewrite blanked
    /// syntax (such as `[x]`) before parsing, so `parenthesized_expression`
    /// can tell a single-element collection expression from real parentheses.
    orig_src: &'a [u8],
    nodes: &'a [Node],
    language: &'static Language,
    kinds: Kinds,
    line_starts: Vec<u32>,
    facts: Facts,
    stack: Vec<Frame>,
    /// `const f = () => {}` / `f = lambda ...`: the definition node and the name
    /// the binding gives it. A function expression has no name of its own; the
    /// binding is the name, exactly as the lexer reads it.
    bound: Vec<(u32, String)>,
    /// Nodes whose statement an enclosing arm already wrote as one event: the
    /// members of an enum are a single assignment to the lexer, so visiting
    /// each one on its own must not write a second, unpaired event.
    consumed: Vec<u32>,
    /// Enum members by (owner, name), and every member name: a reference to a
    /// variant is a call the resolver can tie back to the member.
    enum_members: std::collections::HashSet<(String, String)>,
    variant_names: std::collections::HashSet<String>,
    /// The identifier that declares a member. Visiting it as a reference would
    /// mark every variant used by its own declaration.
    declared_variants: std::collections::HashSet<u32>,
    /// Names bound as locals or parameters, by symbol index: a bare name used
    /// as a value references a function only when no local binding shadows it.
    local_names: std::collections::HashMap<usize, std::collections::HashSet<String>>,
    /// `hidden void f(void);`: the macro that opened the declaration, read by
    /// the item's own node and spent on the declaration inside it.
    macro_prefix: Option<String>,
    /// The line a declaration's statement starts on, by declaration node: the
    /// lexer opens a statement at the first token after the previous `;`, so
    /// `TEST_END` and `seq_define(…)` — macro invocations with no `;` of their
    /// own — put the declaration that follows them on the macro's line while
    /// the declaration's own line is the later one (c corpus, 6 files).
    statement_lines: std::collections::HashMap<u32, u32>,
    /// The form text a call node already produced, by node id. A block value is
    /// read twice — once for the value the assignment carries, once when the
    /// walk reaches the statements inside it — and the second read pushed a
    /// second `Call` for the same source call. Returning the first text keeps
    /// one call and one index, which is what the text in the event refers to
    /// (P5-11).
    call_texts: std::collections::HashMap<u32, String>,
    in_kotlin_expr_body: bool,
    /// Depth inside an `export`/`export default` statement: a declaration
    /// entered while it is non-zero is the module's exported API.
    export_depth: usize,
    /// Decorators read before the declaration they decorate (Python writes
    /// them as siblings), waiting for that declaration to open.
    pending_annotations: Vec<String>,
    /// Depth inside `(...)` or `[...]` while forming expressions; the lexer
    /// does not split a multiline binary expression at a newline inside
    /// delimiters.
    delim_depth: usize,
    /// `name := func(...) { ... }` / `var name = func(...) { ... }`: maps the
    /// `func_literal` node to the function symbol created for its binding so
    /// the walk enters that symbol's frame for the literal's body.
    go_literal_frames: std::collections::HashMap<u32, usize>,
    /// The keys of `facts.symbols[..keys_upto]`, for `add_symbol`'s "is this
    /// key taken" test. Symbols are only ever appended and no key is rewritten
    /// once pushed, so indexing the tail before each test answers exactly what
    /// a scan of every symbol answered, without the O(symbols) scan per add.
    keys: std::collections::HashSet<String>,
    keys_upto: usize,
    /// How deep the reader is inside its recursive value readers (`form`,
    /// `path_of`, `decl_value`): a call recurses through its callee and
    /// receiver, a path through its subscripts, and a nested expression
    /// `((((…))))` nests once per delimiter. A `Cell` because `path_of` reads
    /// with `&self`. Bounded so a pathological input costs a truncated value,
    /// not the process stack.
    reader_depth: std::cell::Cell<u32>,
}

/// The deep language for a lexer tag (`langs::Language::tag`), or `None` when
/// this path has no grammar for it. The pipeline uses this to pick the deep
/// path for exactly the files whose facts it can produce.
pub fn lang_for(tag: &str) -> Option<Lang> {
    // `auto` picks only languages whose record reliably beats the lexer. Go and
    // Java have tables (see `lang_for_forced`) but their records still lose the
    // lexer's artefacts often enough that the guard keeps the lexer on most
    // files, so choosing them automatically would pay for a second parse and
    // then throw it away.
    // `RG_AUDIT=1` asks for the guard's verdict on every language this build can
    // parse, including the ones `auto` will not pay a second parse for. The
    // audit that decides whether a language is ready to enter `auto` needs that
    // number, and `--deep` cannot give it: it forces the CST on every file
    // instead of comparing the two readers. Measurement only, off by default.
    if std::env::var_os("RG_AUDIT").is_some() {
        return lang_for_forced(tag);
    }
    match tag {
        "PY" | "JS" | "TS" | "RS" | "CLJ" => lang_for_forced(tag),
        _ => None,
    }
}

/// The languages this build can parse at all, whether or not `auto` would pick
/// them. `--deep` uses this, so a caller can still ask for the CST on a language
/// whose record is better for calls than the lexer's even where the guard would
/// keep the lexer.
pub fn lang_for_forced(tag: &str) -> Option<Lang> {
    match tag {
        "PY" => Some(Lang::Python),
        "JS" => Some(Lang::JavaScript),
        "TS" => Some(Lang::TypeScript),
        "RS" => Some(Lang::Rust),
        "GO" => Some(Lang::Go),
        "JAVA" => Some(Lang::Java),
        "C" => Some(Lang::C),
        "CPP" => Some(Lang::Cpp),
        "CS" => Some(Lang::CSharp),
        "KT" => Some(Lang::Kotlin),
        "SCALA" => Some(Lang::Scala),
        "SWIFT" => Some(Lang::Swift),
        "OBJC" => Some(Lang::ObjC),
        "PHP" => Some(Lang::Php),
        "RB" => Some(Lang::Ruby),
        "DART" => Some(Lang::Dart),
        "EX" => Some(Lang::Elixir),
        "HS" => Some(Lang::Haskell),
        "LUA" => Some(Lang::Lua),
        "R" => Some(Lang::R),
        "SOL" => Some(Lang::Solidity),
        "SQL" => Some(Lang::Sql),
        "SH" => Some(Lang::Shell),
        "GROOVY" => Some(Lang::Groovy),
        "JL" => Some(Lang::Julia),
        "VB" => Some(Lang::VisualBasic),
        "PAS" => Some(Lang::Pascal),
        "COBOL" => Some(Lang::Cobol),
        "NIM" => Some(Lang::Nim),
        "CR" => Some(Lang::Crystal),
        "ZIG" => Some(Lang::Zig),
        "D" => Some(Lang::D),
        "FS" => Some(Lang::FSharp),
        "ML" => Some(Lang::Ocaml),
        "ELM" => Some(Lang::Elm),
        "M" => Some(Lang::Matlab),
        "ERL" => Some(Lang::Erlang),
        "CLJ" => Some(Lang::Clojure),
        "TCL" => Some(Lang::Tcl),
        "AWK" => Some(Lang::Awk),
        "PL" => Some(Lang::Perl),
        "PS1" => Some(Lang::PowerShell),
        "F90" => Some(Lang::Fortran),
        // JSON stays out: a data file has no symbols, calls or imports to
        // read, so the CST would add the module symbol the lexer already
        // writes and nothing else. See `tests/facts_rust_json.rs`.
        _ => None,
    }
}

/// Read a file's facts off its CST.
pub fn extract(root: &[u8], tree: &Cst, lang: Lang) -> Facts {
    // The C# 12 primary-constructor re-parse lives with the C# reader.
    if let Some(facts) = Walker::csharp_primary_constructor_retry(root, tree, lang) {
        return facts;
    }
    let mut walker = Walker::new(root, tree, lang);
    walker.run();
    if lang == Lang::R {
        let st = walker.augment_r_host_a();
        walker.augment_r_host_b(st);
    }
    if lang == Lang::Ruby {
        walker.augment_ruby();
        walker.augment_ruby_r46();
        walker.augment_ruby_r2();
    }
    if lang == Lang::Tcl {
        walker.augment_tcl();
    }
    if lang == Lang::Awk {
        walker.augment_awk();
        walker.augment_awk_r50();
    }
    if lang == Lang::PowerShell {
        walker.augment_powershell();
        walker.augment_powershell_r47();
    }
    if lang == Lang::Nim {
        walker.augment_nim();
    }
    if lang == Lang::Lua {
        walker.augment_lua_r34();
    }
    if lang == Lang::Nim {
        walker.augment_nim_r34();
    }
    if lang == Lang::Clojure {
        walker.augment_clojure_r34();
    }
    if lang == Lang::Perl {
        walker.augment_perl_r36();
    }
    if lang == Lang::Haskell {
        walker.augment_haskell_r36();
    }
    if lang == Lang::Fortran {
        walker.augment_fortran_r36();
    }
    if lang == Lang::Cpp {
        walker.augment_cpp_r37();
    }
    if lang == Lang::C {
        walker.augment_c_r37();
    }
    if lang == Lang::Go {
        walker.augment_go_r37();
        if lang == Lang::Go { walker.augment_go_r46(); }
    }
    if lang == Lang::Php {
        walker.augment_php_r38();
    }
    if lang == Lang::Ruby {
        walker.augment_ruby_r38();
    }
    if lang == Lang::Dart {
        walker.augment_dart_r38();
    }
    if lang == Lang::Shell {
        walker.augment_bash_r39();
    }
    if lang == Lang::Solidity {
        walker.augment_solidity_r39();
    }
    if lang == Lang::Lua {
        walker.augment_lua_r39();
        walker.augment_lua_r46();
        walker.augment_lua_r51();
    }
    if lang == Lang::Nim {
        walker.augment_nim_r40();
        walker.augment_nim_r46();
    }
    if lang == Lang::Clojure {
        walker.augment_clojure_r40();
    }
    if lang == Lang::Crystal {
        walker.augment_crystal_r51();
        walker.augment_crystal_r52();
        walker.augment_crystal_r54();
    }
    if lang == Lang::Java {
        walker.augment_java_r40();
        if lang == Lang::Java { walker.augment_java_r46(); }
    }
    if lang == Lang::CSharp {
        walker.augment_csharp_r41();
    }
    if lang == Lang::Solidity {
        walker.augment_solidity();
            walker.augment_solidity_r52();
    }
    if lang == Lang::Php {
        walker.augment_php_host();
        walker.augment_php_r44();
        walker.augment_php_r51();
        walker.augment_php_r2();
    }
    if lang == Lang::C {
        walker.augment_c();
    }
    if lang == Lang::Swift {
        walker.augment_swift_v2();
    }
    if lang == Lang::Rust {
        walker.augment_rust();
        walker.augment_rust_r5();
        walker.augment_rust_r2_01();
        walker.augment_rust_r2_02();
        walker.augment_rust_r2_03();
        walker.augment_rust_r2_05();
        walker.augment_rust_r2_07();
        walker.augment_rust_r2_08();
        walker.augment_rust_r2_13();
        walker.augment_rust_r2_15();
        walker.augment_rust_r2_16();
        walker.augment_rust_r2_19();
    }
    if lang == Lang::Scala {
        walker.augment_scala_v2();
        walker.augment_scala_r2();
    }
    if lang == Lang::Lua {
        let (lt, sb) = walker.augment_lua_host_a();
        let st = walker.augment_lua_host_b(&lt);
        walker.augment_lua_host_c(&lt, &sb, st);
    }
    if lang == Lang::Perl {
        walker.augment_perl();
    }
    if lang == Lang::Dart {
        walker.augment_dart();
        walker.augment_dart_r44();
    }
    if lang == Lang::Shell {
        walker.augment_shell();
        walker.augment_shell_r50();
    }
    if lang == Lang::CSharp {
        walker.augment_csharp();
    }
    if lang == Lang::FSharp {
        walker.augment_fsharp();
        walker.augment_fsharp_r47();
    }
    if lang == Lang::Zig {
        walker.augment_zig();
        walker.augment_zig_r47();
    }
    if matches!(lang, Lang::JavaScript | Lang::TypeScript | Lang::Tsx) {
        walker.augment_js();
        if matches!(lang, Lang::TypeScript | Lang::Tsx) { walker.augment_typescript_r45(); }
        if lang == Lang::JavaScript { walker.augment_javascript_r48(); }
        if lang == Lang::JavaScript { walker.augment_javascript_r54(); }
    }
    if lang == Lang::Python {
        walker.augment_python();
        if lang == Lang::Python { walker.augment_python_r45(); }
    }
    if lang == Lang::Pascal {
        walker.augment_pascal();
        walker.augment_pascal_r43();
        walker.augment_pascal_r49b();
        walker.augment_pascal_lane3_control();
        walker.augment_pascal_lane3_control_v2();
    }
    if lang == Lang::CSharp {
        walker.augment_csharp_r30();
        walker.augment_csharp_r2();
    }
    if lang == Lang::Clojure {
        walker.augment_clojure();
    }
    if lang == Lang::VisualBasic {
        walker.augment_vb();
        walker.augment_vb_r49();
        walker.augment_vbnet_r52();
    }
    if lang == Lang::Cpp {
        walker.augment_cpp();
    }
    if lang == Lang::Cobol {
        walker.augment_cobol();
    }
    if lang == Lang::Fortran {
        walker.augment_fortran();
        walker.augment_fortran_r42();
    }
    if lang == Lang::Sql {
        walker.augment_sql();
        walker.augment_sql_r52();
    }
    if lang == Lang::Elixir {
        walker.augment_elixir();
        walker.augment_elixir_r49();
    }
    if lang == Lang::Ocaml {
        walker.augment_ocaml();
        walker.augment_ocaml_r49();
    }
    if lang == Lang::D {
        walker.augment_d();
        walker.augment_d_r49();
    }
    if lang == Lang::Julia {
        walker.augment_julia();
        walker.augment_julia_r48();
    }
    if lang == Lang::Elm {
        walker.augment_elm();
    }
    if lang == Lang::Matlab {
        walker.augment_matlab();
    }
    if lang == Lang::Erlang {
        walker.augment_erlang();
    }
    if lang == Lang::Haskell {
        walker.augment_haskell();
        if lang == Lang::Haskell { walker.augment_haskell_r45(); }
    }
    if lang == Lang::ObjC {
        walker.augment_objc_full();
        walker.augment_objc_r42();
    }
    if lang == Lang::Kotlin {
        walker.augment_kotlin();
        walker.augment_crystal_r49b();
        walker.augment_kotlin_r42();
        walker.augment_kotlin_r2();
    }
    if lang == Lang::Java {
        walker.augment_java();
        // Every Java reader above can emit an import; the last one has run, so
        // this is the only place the prefixes can be dropped once and for all.
        walker.prune_java_import_prefixes();
        walker.normalize_java_calls();
    }
    if lang == Lang::Scala {
        walker.augment_scala();
        walker.augment_scala_r43();
        walker.augment_scala_l3();
    }
    if lang == Lang::Swift {
        walker.augment_swift();
        walker.augment_swift_r43();
    }
    if lang == Lang::Groovy {
        walker.augment_groovy_annotations();
    }
    #[cfg(feature = "coroner-facts")]
    coroner::annotate(&mut walker.facts, walker.src, tree, lang);
    walker.facts





}


impl<'a> Walker<'a> {
    pub(crate) fn new(src: &'a [u8], tree: &'a Cst, lang: Lang) -> Self {
        let mut facts = Facts { tag: tag(lang).to_string(), ..Facts::default() };
        facts.symbols.push(Symbol { key: "<module>".into(), kind: KIND_MODULE, line: 1, ..Symbol::default() });
        Walker {
            src,
            orig_src: src,
            nodes: &tree.nodes,
            language: lang.language(),
            kinds: kinds(lang),
            line_starts: line_starts(src),
            facts,
            stack: vec![Frame { node: tree.root, symbol: 0, class: String::new(), receiver: String::new(), container: false, defines: None }],
            bound: Vec::new(),
            consumed: Vec::new(),
            enum_members: std::collections::HashSet::new(),
            variant_names: std::collections::HashSet::new(),
            declared_variants: std::collections::HashSet::new(),
            local_names: std::collections::HashMap::new(),
            macro_prefix: None,
            statement_lines: std::collections::HashMap::new(),
            call_texts: std::collections::HashMap::new(),
            in_kotlin_expr_body: false,
            export_depth: 0,
            pending_annotations: Vec::new(),
            delim_depth: 0,
            go_literal_frames: std::collections::HashMap::new(),
            keys: std::collections::HashSet::new(),
            keys_upto: 0,
            reader_depth: std::cell::Cell::new(0),
        }
    }































































    pub(crate) fn run(&mut self) {
        if self.is_c() {
            self.c_includes();
        }
        if self.nodes.is_empty() {
            return;
        }
        // An explicit stack, not recursion: a nesting bomb must cost memory, not
        // the process stack.
        let mut pending: Vec<(u32, bool)> = vec![(self.stack[0].node, false)];
        let mut children: Vec<u32> = Vec::new();
        while let Some((id, leaving)) = pending.pop() {
            if leaving {
                self.leave(id);
                continue;
            }
            self.enter(id);
            pending.push((id, true));
            children.clear();
            let mut child = self.nodes[id as usize].first_child;
            while child != NONE {
                children.push(child);
                child = self.nodes[child as usize].next_sibling;
            }
            for &child in children.iter().rev() {
                pending.push((child, false));
            }
        }
        // Objective-C headers declare their methods where the grammar has no
        // node to hold them: `- (void)runBenchmark;` comes back as a macro call
        // or nothing at all, so the line carried no event and every declaration
        // in every header was a loss. The lexer reads the line's words - `void`
        // in a return type is `0`, a pointer type contributes its name - and
        // that is what the line says, so it is read from the line.
        if self.facts.tag == "OBJC" {
            self.objc_method_lines();
        }
        if self.language.name == "scala" {
            self.scala_import_lines();
        }
        // The lexer's `lines` is the line of its EOF token, which is one past
        // the last line break: `"a\n"` is two lines to it.
        let line = self.line_starts.len() as u32;
        self.facts.lines = line;
        self.facts.symbols[0].end_line = line;
    }

    // -- tree helpers -------------------------------------------------------

    #[inline]
    pub(crate) fn kind(&self, id: u32) -> &'static str {
        self.language.name(self.nodes[id as usize].kind)
    }

    #[inline]
    pub(crate) fn node(&self, id: u32) -> Node {
        self.nodes[id as usize]
    }

    /// The text of a leaf the grammar spells as a soft keyword. It is a name
    /// wherever the mapping reads a name: `match.group(1)`, `type(x)`,
    /// `case = ...`. Anywhere else the same kind is unreachable, because the
    /// statement kinds (`match_statement`, `case_clause`) are nodes, not leaves.
    pub(crate) fn soft_name(&self, id: u32) -> Option<String> {
        if self.node(id).first_child != NONE || self.kinds.soft.is_empty() {
            return None;
        }
        let kind = self.kind(id);
        if !self.kinds.soft.contains(&kind) {
            return None;
        }
        let text = self.text(id);
        (!text.is_empty()).then(|| String::from_utf8_lossy(text).into_owned())
    }

    #[inline]
    pub(crate) fn text(&self, id: u32) -> &'a [u8] {
        let node = self.node(id);
        &self.src[node.start as usize..node.end as usize]
    }

    pub(crate) fn text_string(&self, id: u32) -> String {
        String::from_utf8_lossy(self.text(id)).into_owned()
    }

    pub(crate) fn line_of(&self, offset: u32) -> u32 {
        match self.line_starts.binary_search(&offset) {
            Ok(index) => index as u32 + 1,
            Err(index) => index as u32,
        }
    }

    #[inline]
    pub(crate) fn line(&self, id: u32) -> u32 {
        self.line_of(self.node(id).start)
    }

    pub(crate) fn end_line(&self, id: u32) -> u32 {
        self.line_of(self.node(id).end.saturating_sub(1))
    }

    pub(crate) fn children(&self, id: u32) -> Vec<u32> {
        let mut out = Vec::new();
        let mut child = self.node(id).first_child;
        while child != NONE {
            out.push(child);
            child = self.node(child).next_sibling;
        }
        out
    }

    pub(crate) fn child_of_kind(&self, id: u32, kind: &str) -> Option<u32> {
        self.nth_child_of_kind(id, kind, 0)
    }

    /// The `nth` child of a kind, in order: Go writes a method's receiver list
    /// before its parameter list, so the list a definition wants is the second.
    pub(crate) fn nth_child_of_kind(&self, id: u32, kind: &str, nth: usize) -> Option<u32> {
        let mut seen = 0;
        let mut child = self.node(id).first_child;
        while child != NONE {
            if self.kind(child) == kind {
                if seen == nth {
                    return Some(child);
                }
                seen += 1;
            }
            child = self.node(child).next_sibling;
        }
        None
    }

    /// The text of a leaf that spells a name.
    ///
    /// The kind alone is not enough: a grammar gives a keyword reused as an
    /// identifier its own kind (`match.group(...)` has an object of kind
    /// `match`, `type` and `case` the same), and a name is what the source
    /// says it is. A leaf whose text is an identifier is a name whatever label
    /// the grammar put on it; punctuation, string literals and numbers are not.
    pub(crate) fn leaf_name(&self, id: u32) -> Option<String> {
        let node = self.node(id);
        if node.first_child != NONE {
            return None;
        }
        let text = self.text(id);
        let text = if self.language.name == "csharp" && text.starts_with(b"@") && text.len() > 1 && text[1] != b'"' {
            &text[1..]
        } else {
            text
        };
        // Go and C# identifiers may be Unicode (`s.ƒ(s)`): a leaf that starts
        // with a non-ASCII byte is the name, not a token to skip.
        let unicode = matches!(self.language.name, "csharp" | "go");
        let first = *text.first()?;
        if !(first.is_ascii_alphabetic() || first == b'_' || (unicode && first >= 0x80)) {
            return None;
        }
        if !text.iter().all(|byte| {
            byte.is_ascii_alphanumeric() || *byte == b'_' || *byte == b'$' || (unicode && *byte >= 0x80)
        }) {
            return None;
        }
        Some(String::from_utf8_lossy(text).into_owned())
    }

    pub(crate) fn has_kind(&self, id: u32, kinds: &[&str]) -> bool {
        kinds.contains(&self.kind(id))
    }

    /// The first child that is neither punctuation nor a keyword we skip.
    pub(crate) fn expression_child(&self, id: u32) -> Option<u32> {
        self.children(id).into_iter().find(|&child| !self.is_layout(child))
    }

    /// Punctuation and keywords: nodes with no children whose text is not a
    /// name. They never carry a value of their own.
    pub(crate) fn is_layout(&self, id: u32) -> bool {
        let node = self.node(id);
        if node.first_child != NONE {
            return false;
        }
        if matches!(self.facts.tag.as_str(), "RB" | "CR")
            && matches!(
                self.kind(id),
                "instance_variable" | "class_variable" | "global_variable" | "simple_symbol" | "symbol" | "true" | "false" | "nil"
            )
        {
            return false;
        }
        if self.facts.tag == "PHP" && self.kind(id) == "variable_name" {
            return false;
        }
        let text = self.text(id);
        if text.is_empty() {
            return true;
        }
        // A keyword's kind is its own spelling (`await`, `new`, `if`); an
        // identifier's kind is `identifier`. That is what tells `await x` from
        // `x` without a keyword list per language. A soft keyword is the
        // exception: `match` spelled that way is a name unless the grammar
        // built a statement out of it, and a statement is a node, not a leaf.
        // `true` and `false` are literals, not punctuation: the lexer reads
        // them as names (Rust) or constants, but never as nothing.
        if matches!(
            self.kind(id),
            "identifier"
                | "type_identifier"
                | "property_identifier"
                | "private_property_identifier"
                | "field_identifier"
                | "shorthand_property_identifier"
                | "true"
                | "false"
                // `null` is a literal, not punctuation: the lexer writes it as
                // the name `n:null`, so a return that read it as layout wrote
                // the constant 0 and lost the value.
                | "null"
                // A number is a value, and Python writes `.01` with no digit
                // before the dot: read as punctuation it left the record, so
                // `time.sleep(.01)` formed as a call with no argument at all.
                | "number"
                | "integer"
                | "float"
                // Java writes a float with no digit before the dot (`.005`), so
                // the character test below read it as punctuation and every
                // call that took one lost the argument: `assertEquals(1.0, x,
                // .005, "msg")` formed as `c(0;[0,c(8),0,0])` there and
                // `c(0;[0,c(8),0])` here.
                | "floating_point_literal"
                // A regex literal is a value, not punctuation: the lexer
                // writes it as the constant 0, and dropping it as layout lost
                // one argument from every call that takes a regex
                // (`arg.replace(/x/, 's')`, 69 js first-loss rows).
                | "regex"
                // C# `$"{...}"` is a single token leaf with no children; read as
                // layout it was skipped by `arguments` and `merge_form` before
                // `form` could parse its interpolation holes.
                | "interpolated_string_literal"
                | "self"
                | "this"
                | "super"
                | "_"
        ) {
            return false;
        }
        // `{ type, value, line }`: in the JavaScript family a shorthand
        // property whose name is a keyword in another position carries that
        // keyword's kind and read as layout, so the property left the record.
        // Python's `from` is a real keyword (`from x import y`) and must stay
        // layout: reading it as a name cost 15 python files.
        if matches!(self.language.name, "javascript" | "typescript" | "tsx")
            && matches!(self.kind(id), "type" | "from" | "of" | "satisfies")
        {
            return false;
        }
        // `validate(defs.async, node, "async", async)`: `async` keeps its
        // keyword kind wherever it stands, so a variable of that name read as
        // layout and the argument left the call. It modifies something only
        // when that thing follows it inside the same node (`async function`,
        // `async x => …`, `async get() {}`, `async *gen()`); with nothing after
        // it, or punctuation and operators, it is the value.
        if matches!(self.language.name, "javascript" | "typescript" | "tsx") && self.kind(id) == "async" {
            return !self.async_is_a_name(id);
        }
        // `preload(href, as, options)`: `as` keeps its keyword kind as a
        // variable too, so react-dom's argument and oauth's `const as = …`
        // left every value that read them, where the lexer reads the name.
        if matches!(self.language.name, "javascript" | "typescript" | "tsx") && self.kind(id) == "as" {
            return !self.as_is_a_name(id);
        }
        if self.kind(id).as_bytes() == text {
            // Python spells its three constants as keywords, and the lexer
            // reads each of them as a name: `default=True` is
            // `["k","default",["n","True"]]`, not a constant. Dropping them as
            // layout lost the keyword argument's value on every Python call.
            if self.language.name == "python" && matches!(self.kind(id), "True" | "False" | "None") {
                return false;
            }
            return !self.kinds.soft.contains(&self.kind(id));
        }
        // A Go raw string is one constant: it opens with a backtick, which this
        // filter took for punctuation, so `f(`re`)` lost its only argument.
        // Kotlin spells identifiers that way, and there the word is a name, not
        // a value, so the character counts only for Go.
        // A C# verbatim string opens with `@"` (or `$@"` / `@$"`) and a C#
        // verbatim identifier opens with `@name`, both of which would be
        // dropped as punctuation if not counted as values.
        let raw_string = (text[0] == b'`' && matches!(self.kinds.family, Family::Go))
            || (self.facts.tag == "LUA" && self.kind(id) == "string")
            || (self.language.name == "csharp" && (text.starts_with(b"@\"") || (text[0] == b'@' && text.len() > 1 && (text[1].is_ascii_alphabetic() || text[1] == b'_'))));
        !(text[0].is_ascii_alphanumeric() || text[0] == b'_' || text[0] == b'"' || text[0] == b'\'' || raw_string || (self.language.name == "csharp" && text[0] >= 0x80))
    }

    /// Whether an `async` leaf is a name rather than the modifier of what
    /// follows it. The modified thing is its next sibling: a word (`function`,
    /// a parameter, a method's key), `*`, a parameter list or a computed key.
    /// A call's argument list after it makes it the callee (`async(cb)`).
    fn async_is_a_name(&self, id: u32) -> bool {
        let next = self.node(id).next_sibling;
        if next == NONE {
            return true;
        }
        if matches!(self.kind(next), "arguments" | "in" | "instanceof" | "as" | "satisfies") {
            return true;
        }
        let first = self.text(next).first().copied().unwrap_or(b',');
        !(first.is_ascii_alphabetic() || matches!(first, b'_' | b'$' | b'#' | b'*' | b'(' | b'[' | b'<') || first >= 0x80)
    }

    /// Whether an `as` leaf is a name rather than the keyword of an alias or a
    /// cast. The keyword always has what it binds or casts to after it in the
    /// same node (`* as ns`, `a as b`, `x as T`, `x as [A, B]`); the name has
    /// nothing after it, a call's arguments, or punctuation (`as.x`, `as]`).
    fn as_is_a_name(&self, id: u32) -> bool {
        let next = self.node(id).next_sibling;
        if next == NONE || self.kind(next) == "arguments" {
            return true;
        }
        if self.node(next).first_child != NONE {
            return false;
        }
        let first = self.text(next).first().copied().unwrap_or(b',');
        !(first.is_ascii_alphabetic() || matches!(first, b'_' | b'$' | b'#') || first >= 0x80)
    }

    // -- frames and symbols -------------------------------------------------

    pub(crate) fn frame(&self) -> &Frame {
        self.stack.last().expect("the module frame is never popped")
    }

    pub(crate) fn add_symbol(&mut self, name: String, owner: String, kind: u8, line: u32, params: Vec<String>) -> usize {
        let base = if owner.is_empty() { name.clone() } else { format!("{owner}.{name}") };
        let key = self.unique_key(base, line);
        self.facts.symbols.push(Symbol { key, name, owner, kind, line, end_line: line, params, ..Symbol::default() });
        self.facts.symbols.len() - 1
    }

    /// One enum case as a member of the enum that declares it: `State.active`
    /// with owner `State`. The owner is the frame's class, which the enum's
    /// own body set when it opened.
    fn enum_variant_member(&mut self, id: u32) {
        let owner = self.frame().class.clone();
        if owner.is_empty() {
            return;
        }
        let Some(member) = self.variant_name_node(id) else {
            return;
        };
        let name = self.text_string(member);
        let line = self.line(id);
        self.declared_variants.insert(member);
        self.enum_members.insert((owner.clone(), name.clone()));
        self.variant_names.insert(name.clone());
        if self
            .facts
            .symbols
            .iter()
            .any(|symbol| symbol.owner == owner && symbol.name == name && symbol.line == line)
        {
            return;
        }
        self.add_symbol(name, owner, KIND_FUNCTION, line, Vec::new());
    }

    /// The identifier that names an enum member: the node itself when it is a
    /// name, else its first name child (`enum_variant`, `enum_case_declaration`,
    /// `enum_entry`, `enum_constant`).
    fn variant_name_node(&self, id: u32) -> Option<u32> {
        if matches!(self.kind(id), "identifier" | "simple_identifier" | "type_identifier") {
            return Some(id);
        }
        self.children(id)
            .into_iter()
            .find(|&child| matches!(self.kind(child), "identifier" | "simple_identifier" | "type_identifier"))
    }

    /// TypeScript names a class field or an interface member with a
    /// `property_identifier` (or a `private_property_identifier` for `#x`).
    fn ts_member_name(&self, id: u32) -> Option<u32> {
        self.children(id)
            .into_iter()
            .find(|&child| matches!(self.kind(child), "property_identifier" | "private_property_identifier" | "identifier"))
    }

    /// Dart lists plain enum values as bare identifiers in the enum body, and
    /// enhanced ones as entries with their own node. Each is a member of the
    /// enum named by the enclosing declaration.
    fn dart_enum_members(&mut self, id: u32) {
        let owner = self.frame().class.clone();
        if owner.is_empty() {
            return;
        }
        let members: Vec<u32> = self
            .children(id)
            .into_iter()
            .filter(|&child| matches!(self.kind(child), "identifier" | "enum_constant"))
            .collect();
        for node in members {
            let Some(member) = self.variant_name_node(node) else {
                continue;
            };
            let name = self.text_string(member);
            let line = self.line(node);
            self.declared_variants.insert(member);
            self.enum_members.insert((owner.clone(), name.clone()));
            self.variant_names.insert(name.clone());
            if self
                .facts
                .symbols
                .iter()
                .any(|symbol| symbol.owner == owner && symbol.name == name && symbol.line == line)
            {
                continue;
            }
            self.add_symbol(name, owner.clone(), KIND_FUNCTION, line, Vec::new());
        }
    }

    /// TypeScript lists enum members as `property_identifier` (or a
    /// `enum_assignment` holding one). Each is a member of the enum named by
    /// the enclosing declaration, so `E.A` has a row to reference.
    fn ts_enum_members(&mut self, id: u32) {
        let owner = self.frame().class.clone();
        if owner.is_empty() {
            return;
        }
        for child in self.children(id) {
            let member = match self.kind(child) {
                "property_identifier" | "identifier" => Some(child),
                "enum_assignment" => self
                    .children(child)
                    .into_iter()
                    .find(|&inner| matches!(self.kind(inner), "property_identifier" | "identifier")),
                _ => None,
            };
            if let Some(member) = member {
                let line = self.line(child);
                self.declare_member(member, owner.clone(), line);
            }
        }
    }

    /// `U: T` in a generic list binds the parameter to its first bound, so a
    /// path `U::N` can find the associated constant `T.N`.
    fn rust_type_parameter(&mut self, id: u32) {
        let children = self.children(id);
        let name = children.iter().find_map(|&child| self.leaf_name(child));
        let bound = children
            .iter()
            .find(|&&child| matches!(self.kind(child), "trait_bound" | "trait_bounds"))
            .and_then(|&bounds| {
                self.leaf_name(bounds)
                    .or_else(|| self.children(bounds).into_iter().find_map(|child| self.leaf_name(child)))
            });
        if let (Some(name), Some(bound)) = (name, bound) {
            if name != bound && !self.facts.vars.iter().any(|pair| pair.0 == name) {
                self.facts.vars.push((name, bound));
            }
        }
    }

    /// A constant or static field declares a member like an enum case does:
    /// `Type.N` in Rust, `A` in a Go const block, `Type.FIELD` in Java and
    /// Kotlin, `Class.ATTR` in Python, `Type.N` in C#. The owner is the
    /// enclosing type, or empty for a package-level constant.
    fn member_declaration(&mut self, id: u32) {
        let owner = self.frame().class.clone();
        let line = self.line(id);
        match self.kind(id) {
            "const_item" | "const_spec" => {
                if let Some(member) = self.variant_name_node(id) {
                    self.declare_member(member, owner, line);
                }
            }
            "field_declaration" => {
                self.declarator_members(id, &owner);
                self.direct_declarator_members(id, &owner);
            }
            "property_declaration" => {
                self.declarator_members(id, &owner);
                if let Some(head) = self.child_of_kind(id, "property_head") {
                    if let Some(member) = self.variant_name_node(head) {
                        let line = self.line(head);
                        self.declare_member(member, owner, line);
                    }
                }
            }
            "assignment" => {
                if let Some(target) = self.children(id).into_iter().find(|&child| !self.is_layout(child)) {
                    if matches!(self.kind(target), "identifier" | "attribute") {
                        self.declare_member(target, owner, line);
                    }
                }
            }
            // TypeScript class fields and interface/abstract members. `#x`
            // and `private x` are both members: the graph records names, not
            // access, so an outside `obj.x` is still a reference to x.
            "property_signature" | "method_signature" | "abstract_method_signature" => {
                if let Some(member) = self.ts_member_name(id) {
                    let line = self.line(member);
                    self.declare_member(member, owner, line);
                }
            }
            // A class field is a member whatever its modifier. A field whose
            // value is a function is already declared by `field`, and a private
            // one is spelled without its `#` there, so this arm matches that
            // spelling and never doubles the row.
            "public_field_definition" | "field_definition" => {
                let children = self.children(id);
                if let Some(equal) = children.iter().position(|&child| self.kind(child) == "=") {
                    if children.get(equal + 1).is_some_and(|&value| self.kinds.definitions.iter().any(|def| def.kind == self.kind(value))) {
                        return;
                    }
                }
                if let Some(member) = self.ts_member_name(id) {
                    let mut name = self.text_string(member);
                    if name.starts_with('#') {
                        name.remove(0);
                    }
                    if !name.is_empty() && !self.facts.symbols.iter().any(|symbol| symbol.owner == owner && symbol.name == name) {
                        self.enum_members.insert((owner.clone(), name.clone()));
                        self.variant_names.insert(name.clone());
                        let line = self.line(member);
                        self.add_symbol(name, owner, KIND_FUNCTION, line, Vec::new());
                    }
                }
            }
            "annotated" => {
                if let Some(target) = self.children(id).into_iter().find(|&child| !self.is_layout(child)) {
                    if matches!(self.kind(target), "identifier" | "attribute") {
                        self.declare_member(target, owner, line);
                    }
                }
            }
            _ => {}
        }
    }

    /// The names a field or property declaration binds: Java writes a
    /// `variable_declarator` per name, C# and Kotlin wrap them in a
    /// `variable_declaration`.
    fn declarator_members(&mut self, id: u32, owner: &str) {
        for child in self.children(id) {
            match self.kind(child) {
                "variable_declarator" => {
                    if let Some(member) = self.variant_name_node(child) {
                        let line = self.line(child);
                        self.declare_member(member, owner.to_string(), line);
                    }
                }
                "variable_declaration" => self.declarator_members(child, owner),
                _ => {}
            }
        }
    }

    /// Names written directly in a declaration, for a grammar that has no
    /// declarator node: C# `public const int N = 1;` puts N beside the type.
    /// A name is a declarator when the next child is a value, a separator or
    /// the end, which leaves a user type before it alone.
    fn direct_declarator_members(&mut self, id: u32, owner: &str) {
        let children = self.children(id);
        for (at, &child) in children.iter().enumerate() {
            if self.kind(child) != "identifier" {
                continue;
            }
            let next = children.get(at + 1).map(|&node| self.kind(node));
            if at + 1 == children.len() || matches!(next, Some("=" | "," | ";" | "[")) {
                let line = self.line(child);
                self.declare_member(child, owner.to_string(), line);
            }
        }
    }

    fn declare_member(&mut self, member: u32, owner: String, line: u32) {
        let name = self.text_string(member);
        self.declared_variants.insert(member);
        self.enum_members.insert((owner.clone(), name.clone()));
        self.variant_names.insert(name.clone());
        if self
            .facts
            .symbols
            .iter()
            .any(|symbol| symbol.owner == owner && symbol.name == name && symbol.line == line)
        {
            return;
        }
        self.add_symbol(name, owner, KIND_FUNCTION, line, Vec::new());
    }

    /// Record a reference to an enum member as a call: `State::Active` and
    /// `State.ACTIVE` name the member with its owner, `Active` and `.active`
    /// only by name. A name no enum declares is left alone, so an ordinary
    /// identifier costs one set lookup.
    fn note_variant_reference(&mut self, id: u32) {
        if self.declared_variants.contains(&id) {
            return;
        }
        let line = self.line(id);
        match self.kind(id) {
            "identifier" | "simple_identifier" | "type_identifier" => {
                let name = self.text_string(id);
                // Go's exported names are capitalized and visible to every file
                // of the package: a bare exported name is a reference to a
                // package symbol that may be declared in another file. A
                // declaration's own name is marked and skipped above.
                let exported = self.facts.tag == "GO" && name.chars().next().is_some_and(|ch| ch.is_ascii_uppercase());
                if self.variant_names.contains(&name) || exported {
                    self.push_call_once(name, line);
                }
            }
            "implicit_member_expression" => {
                let name = self.member_name(id);
                if !name.is_empty() && self.variant_names.contains(&name) {
                    self.push_call_once(name, line);
                }
            }
            "navigation_expression" | "scoped_identifier" | "scoped_type_identifier"
            | "qualified_identifier" | "path" | "member_expression" | "field_expression"
            | "field_access" | "member_access" | "member_access_expression" | "attribute" => {
                // A scoped path (U::N) is read from its text: path_of names only
                // the leaf, which loses the owner the resolver needs.
                let path = if matches!(self.kind(id), "scoped_identifier" | "scoped_type_identifier" | "qualified_identifier") {
                    self.text_string(id).split_whitespace().collect::<String>().replace("::", ".")
                } else {
                    self.path_of(id).replace("::", ".")
                };
                let path = path.trim_start_matches('.');
                let Some((owner, member)) = path.rsplit_once('.') else {
                    return;
                };
                if self.enum_members.contains(&(owner.to_string(), member.to_string())) {
                    self.push_call_once(format!("{owner}.{member}"), line);
                    self.push_call_once(member.to_string(), line);
                } else if self.variant_names.contains(member) {
                    // The owner may be a value, a type parameter or self; the
                    // full path keeps it for the resolver, the bare name is
                    // the fallback when the owner cannot be typed.
                    self.push_call_once(format!("{owner}.{member}"), line);
                    self.push_call_once(member.to_string(), line);
                }
            }
            _ => {}
        }
    }

    /// Record a local binding so a later value reference to the same name is
    /// not read as a reference to a function. Dotted targets are members, not
    /// locals.
    pub(crate) fn note_local(&mut self, name: &str) {
        if name.is_empty() || name.contains('.') {
            return;
        }
        let symbol = self.frame().symbol;
        self.local_names.entry(symbol).or_default().insert(name.to_string());
    }

    /// Whether `name` is bound in the current symbol as a parameter or a local.
    pub(crate) fn is_local(&self, name: &str) -> bool {
        let symbol = self.frame().symbol;
        self.facts.symbols[symbol].params.iter().any(|param| param == name)
            || self.local_names.get(&symbol).is_some_and(|names| names.contains(name))
    }

    /// `push_call` once per (path, line): a node reached twice by two readers
    /// is still one reference.
    pub(crate) fn push_call_once(&mut self, path: String, line: u32) {
        let symbol = self.frame().symbol;
        if !self.facts.symbols[symbol].calls.iter().any(|call| call.path == path && call.line == line) {
            self.push_call(path, line);
        }
    }

    /// `base`, or `base@line` when `base` is taken, or `base@line#n` when
    /// that is taken too: a key is unique within the file.
    pub(crate) fn unique_key(&mut self, base: String, line: u32) -> String {
        for symbol in &self.facts.symbols[self.keys_upto..] {
            self.keys.insert(symbol.key.clone());
        }
        self.keys_upto = self.facts.symbols.len();
        let taken = self.keys.contains(&base);
        let mut key = if taken { format!("{base}@{line}") } else { base };
        // A third symbol of one name on one line repeated `base@line`, and a
        // key is unique within the file; numbered as the lexer numbers it.
        if taken && self.keys.contains(&key) {
            let stem = key;
            let mut n = 2u32;
            key = format!("{stem}#{n}");
            while self.keys.contains(&key) {
                n += 1;
                key = format!("{stem}#{n}");
            }
        }
        key
    }

    pub(crate) fn event(&mut self, text: &str) {
        let symbol = self.frame().symbol;
        let events = &mut self.facts.symbols[symbol].events;
        if !events.is_empty() {
            events.push(',');
        }
        events.push_str(text);
    }

    /// True when `id` is a call whose own callee is a name, so that the call it
    /// records is the value the expression produces: `A()`, `new Foo()`,
    /// `a.b()`. `f()()` records only `f`, and that value is what gets called,
    /// not what the expression produces.

    pub(crate) fn named_call(&self, id: u32) -> bool {
        if !matches!(
            self.kind(id),
            "call" | "call_expression" | "new_expression" | "invocation_expression"
                | "object_creation" | "object_creation_expression"
        ) {
            return false;
        }
        match self.children(id).into_iter().find(|&child| {
            !matches!(self.kind(child), "new" | "argument_list" | "arguments" | "type_arguments" | "(" | ")" | "?.")
        }) {
            Some(callee) => {
                callee != id
                    && !matches!(
                        self.kind(callee),
                        "call" | "call_expression" | "new_expression" | "invocation_expression"
                            | "object_creation" | "object_creation_expression" | "generic_invocation"
                            | "implicit_creation" | "conditional_invocation"
                    )
            }
            None => false,
        }
    }

    /// `Func<int, int> handler = x => x;` and `_creator = a => Make(a);`: a
    /// binding whose value is a lambda holds a function, and the one-pass lexer
    /// opens a symbol under the target's name. Nothing in the tree did, so every
    /// such binding was a symbol the CST never declared.
    pub(crate) fn cs_lambda_symbol(&mut self, id: u32) {
        let children = self.children(id);
        let Some(at) = children.iter().position(|&child| self.kind(child) == "lambda_expression") else {
            return;
        };
        // `cfg.ShouldMapProperty = p => true;` has a `member_access` on the
        // left of `=`, not a bare `identifier`, so read the rightmost name.
        let Some(target) = children[..at]
            .iter()
            .rev()
            .find(|&&child| matches!(self.kind(child), "identifier" | "member_access" | "field_access"))
            .and_then(|&child| self.last_name(child))
        else {
            return;
        };
        if target.is_empty() {
            return;
        }
        let line = self.line(id);
        let owner = self.frame().class.clone();
        self.add_symbol(target, String::new(), KIND_FUNCTION, line, Vec::new());
    }

    /// `handler = (a, b) => f(a, b);` and `cfg.P = x => x;`: in the C#
    /// grammar `=>` has lower precedence than `=`, so a statement-level lambda
    /// assignment parses as `lambda_expression(assignment_expression(lhs, =, params), =>, body)`.
    /// Declare the target as `KIND_FUNCTION` to match the one-pass lexer.
    pub(crate) fn cs_lambda_assignment_symbol(&mut self, id: u32) {
        let Some(lhs) = self.children(id).into_iter().find(|&c| !self.is_layout(c)) else {
            return;
        };
        if self.kind(lhs) != "assignment_expression" {
            return;
        }
        let children = self.children(lhs);
        let Some(at) = children.iter().position(|&child| self.kind(child) == "=") else {
            return;
        };
        let Some(target) = children[..at]
            .iter()
            .rev()
            .find(|&&child| matches!(self.kind(child), "identifier" | "member_access" | "field_access"))
            .and_then(|&child| self.last_name(child))
        else {
            return;
        };
        if target.is_empty() {
            return;
        }
        let line = self.line(id);
        let owner = self.frame().class.clone();
        self.add_symbol(target, String::new(), KIND_FUNCTION, line, Vec::new());
    }

    /// Every call inside a lambda body, block or expression, at any depth. The
    /// shared `c_calls_in_pub` stops at a block and at a nested lambda because a
    /// C/C++ lambda body is entered on its own walk; a C# lambda is not, so its
    /// block has to be read here or not at all.
    pub(crate) fn cs_initializer_vars(&mut self, id: u32) {
        let children: Vec<u32> = self
            .children(id)
            .into_iter()
            .filter(|&c| !self.is_layout(c) && !matches!(self.kind(c), "{" | "}" | ","))
            .collect();
        let mut i = 0;
        while i + 2 < children.len() {
            if self.kind(children[i + 1]) == "=" {
                if let Some(target) = self.leaf_name(children[i]) {
                    self.cs_bind_constructed(target, children[i + 2]);
                }
                i += 3;
            } else {
                i += 1;
            }
        }
    }

    pub(crate) fn lambda_calls(&self, id: u32, out: &mut Vec<u32>) {
        for child in self.children(id) {
            if matches!(
                self.kind(child),
                "invocation_expression" | "object_creation" | "object_creation_expression" | "call_expression"
                    | "generic_invocation" | "conditional_invocation"
            ) {
                out.push(child);
            }
            self.lambda_calls(child, out);
        }
    }

    pub(crate) fn cs_has_error(&self, id: u32) -> bool {
        if self.kind(id) == "ERROR" {
            return true;
        }
        self.children(id).into_iter().any(|c| self.cs_has_error(c))
    }

    pub(crate) fn cs_collect_leaves(&self, id: u32, out: &mut Vec<u32>) {
        let node = self.node(id);
        if node.first_child == NONE {
            if node.start < node.end && !self.kind(id).contains("comment") {
                out.push(id);
            }
            return;
        }
        for child in self.children(id) {
            self.cs_collect_leaves(child, out);
        }
    }

    pub(crate) fn cs_recovered_calls(&mut self, id: u32) {
        let tokens: Vec<u32> = self.children(id);
        self.cs_recovered_calls_tokens(&tokens);
    }

    pub(crate) fn cs_recovered_calls_tokens(&mut self, tokens: &[u32]) {
        let mut at = 0;
        while at < tokens.len() {
            if matches!(
                self.kind(tokens[at]),
                "member_access_expression" | "member_access" | "conditional_member_access"
            ) {
                let name = self.path_of(tokens[at]);
                if !name.is_empty()
                    && at + 1 < tokens.len()
                    && matches!(self.kind(tokens[at + 1]), "(" | "argument_list" | "arguments")
                {
                    let line = self.line(tokens[at]);
                    self.push_call(name, line);
                }
                at += 1;
                continue;
            }
            let Some(mut name) = self.leaf_name(tokens[at]) else {
                at += 1;
                continue;
            };
            if matches!(
                name.as_str(),
                "if" | "for" | "foreach" | "while" | "switch" | "catch" | "using" | "lock" | "fixed"
                    | "checked" | "unchecked" | "sizeof" | "typeof" | "default" | "return" | "throw"
                    | "yield" | "await" | "new" | "class" | "struct" | "interface" | "enum" | "record"
                    | "delegate" | "namespace" | "where" | "when" | "is" | "as" | "in" | "out" | "ref"
            ) {
                at += 1;
                continue;
            }
            if at > 0
                && matches!(
                    self.kind(tokens[at - 1]),
                    "class" | "struct" | "interface" | "enum" | "record" | "namespace"
                )
            {
                at += 1;
                continue;
            }
            let is_new = at > 0 && self.kind(tokens[at - 1]) == "new";
            if name == "this" {
                name = "self".to_string();
            }
            let mut end = at;
            let mut line = self.line(tokens[at]);
            while end + 2 < tokens.len() && matches!(self.kind(tokens[end + 1]), "." | "?." | "::") {
                let Some(seg) = self.leaf_name(tokens[end + 2]) else {
                    break;
                };
                name.push('.');
                name.push_str(&seg);
                line = self.line(tokens[end + 2]);
                end += 2;
            }
            let mut after = end + 1;
            if after < tokens.len() && self.kind(tokens[after]) == "<" {
                let mut depth = 0i32;
                let mut j = after;
                while j < tokens.len() {
                    match self.kind(tokens[j]) {
                        "<" => depth += 1,
                        ">" | ">joined" => {
                            depth -= 1;
                            if depth <= 0 {
                                after = j + 1;
                                break;
                            }
                        }
                        ";" | "{" | "}" => break,
                        _ => {}
                    }
                    j += 1;
                }
            }
            if after < tokens.len() {
                let next_kind = self.kind(tokens[after]);
                if matches!(next_kind, "(" | "argument_list" | "arguments")
                    || (is_new && next_kind == "{")
                {
                    self.push_call(name.clone(), line);
                    let last = name.rsplit('.').next().unwrap_or("");
                    if last.starts_with(|ch: char| ch.is_uppercase()) {
                        let mut scan = at;
                        if is_new && scan > 0 {
                            scan -= 1;
                        }
                        if scan > 1 && self.kind(tokens[scan - 1]) == "=" {
                            let mut t_end = scan - 2;
                            if self.kind(tokens[t_end]) == "]" {
                                let mut depth = 0usize;
                                while t_end > 0 {
                                    match self.kind(tokens[t_end]) {
                                        "]" => depth += 1,
                                        "[" => {
                                            depth -= 1;
                                            if depth == 0 {
                                                break;
                                            }
                                        }
                                        _ => {}
                                    }
                                    t_end -= 1;
                                }
                                if depth != 0 || t_end == 0 {
                                    at = end + 1;
                                    continue;
                                }
                                t_end -= 1;
                            }
                            if let Some(mut target) = self.leaf_name(tokens[t_end]) {
                                while t_end >= 2 && matches!(self.kind(tokens[t_end - 1]), "." | "?.") {
                                    if let Some(prev) = self.leaf_name(tokens[t_end - 2]) {
                                        let prev = if prev == "this" { "self".to_string() } else { prev };
                                        target = format!("{prev}.{target}");
                                        t_end -= 2;
                                    } else {
                                        break;
                                    }
                                }
                                if !target.is_empty() && !target.contains('.') {
                                    self.facts.vars.push((target, last.to_string()));
                                }
                            }
                        }
                    }
                }
            }
            at = end + 1;
        }
    }

    /// Recover statement events (`x`, `a`, `r`) from flat tokens inside a C#
    /// `ERROR` node. `cs_recovered_calls` already recovers calls and `vars`
    /// bindings, but emitted no events, leaving every statement inside an
    /// unparsed property/accessor/method body without an event on its line.
    pub(crate) fn cs_recovered_events(&mut self, id: u32) {
        let children: Vec<u32> = self
            .children(id)
            .into_iter()
            .filter(|&c| {
                let node = self.node(c);
                node.start < node.end && !self.kind(c).contains("comment")
            })
            .collect();
        let mut stmt: Vec<u32> = Vec::new();
        let mut paren_depth = 0i32;
        let mut brace_depth = 0i32;

        for (idx, &child) in children.iter().enumerate() {
            let kind = self.kind(child);
            if Self::is_cs_handled_node(kind) {
                self.cs_emit_recovered_stmt(&stmt);
                stmt.clear();
                paren_depth = 0;
                brace_depth = 0;
                continue;
            }
            match kind {
                "(" | "[" => {
                    paren_depth += 1;
                    stmt.push(child);
                }
                ")" | "]" => {
                    paren_depth = (paren_depth - 1).max(0);
                    stmt.push(child);
                    if kind == ")" && paren_depth == 0 && brace_depth == 0 {
                        if let Some(&first) = stmt.first() {
                            if matches!(
                                self.kind(first),
                                "if" | "while" | "for" | "foreach" | "using" | "lock" | "fixed" | "catch"
                            ) {
                                let next_kind = children.get(idx + 1).map(|&n| self.kind(n)).unwrap_or("");
                                if !matches!(next_kind, "{" | ";") {
                                    self.cs_emit_recovered_stmt(&stmt);
                                    stmt.clear();
                                }
                            }
                        }
                    }
                }
                "{" => {
                    if paren_depth > 0 || brace_depth > 0 || self.cs_is_expr_brace(&stmt) {
                        brace_depth += 1;
                        stmt.push(child);
                    } else {
                        self.cs_emit_recovered_stmt(&stmt);
                        stmt.clear();
                    }
                }
                "}" => {
                    if brace_depth > 0 {
                        brace_depth -= 1;
                        stmt.push(child);
                    } else {
                        self.cs_emit_recovered_stmt(&stmt);
                        stmt.clear();
                    }
                }
                ";" if paren_depth == 0 && brace_depth == 0 => {
                    self.cs_emit_recovered_stmt(&stmt);
                    stmt.clear();
                }
                "=>" if paren_depth == 0 && brace_depth == 0 => {
                    if self.cs_is_accessor_tokens(&stmt) {
                        self.cs_emit_recovered_stmt(&stmt);
                    }
                    stmt.clear();
                }
                "else" if paren_depth == 0 && brace_depth == 0 && stmt.is_empty() => {}
                _ => {
                    stmt.push(child);
                }
            }
        }
        self.cs_emit_recovered_stmt(&stmt);
    }

    fn is_cs_handled_node(kind: &str) -> bool {
        matches!(
            kind,
            "class_declaration"
                | "struct_declaration"
                | "interface_declaration"
                | "enum_declaration"
                | "record_declaration"
                | "method_declaration"
                | "constructor_declaration"
                | "delegate_declaration"
                | "local_function_statement"
                | "field_declaration"
                | "event_field_declaration"
                | "event_declaration"
                | "property_declaration"
                | "indexer_declaration"
                | "operator_declaration"
                | "conversion_operator_declaration"
                | "accessor_declaration"
                | "expression_bodied_member"
                | "local_variable_declaration"
                | "using_declaration"
                | "expression_statement"
                | "return_statement"
                | "throw_statement"
                | "yield_statement"
                | "break_statement"
                | "continue_statement"
                | "if_statement"
                | "for_statement"
                | "foreach_statement"
                | "while_statement"
                | "do_statement"
                | "switch_statement"
                | "try_statement"
                | "catch_clause"
                | "finally_clause"
                | "using_statement"
                | "lock_statement"
                | "fixed_statement"
                | "block"
                | "ERROR"
        )
    }

    fn cs_is_expr_brace(&self, stmt: &[u32]) -> bool {
        let Some(&last) = stmt.last() else {
            return false;
        };
        if matches!(self.kind(last), "=" | "new" | "is" | "=>" | "," | "return" | "yield") {
            return true;
        }
        stmt.iter().any(|&n| self.kind(n) == "new") && matches!(self.kind(last), ")" | "]" | ">" | "identifier")
    }

    fn cs_is_accessor_tokens(&self, stmt: &[u32]) -> bool {
        let Some(&last) = stmt.last() else {
            return false;
        };
        if !matches!(self.kind(last), "get" | "set" | "init" | "add" | "remove") {
            return false;
        }
        stmt[..stmt.len() - 1]
            .iter()
            .all(|&n| matches!(self.kind(n), "public" | "private" | "protected" | "internal"))
    }

    fn cs_emit_recovered_stmt(&mut self, stmt: &[u32]) {
        if stmt.is_empty() {
            return;
        }
        let line = self.line(stmt[0]);
        if self.cs_is_accessor_tokens(stmt) {
            let mut parts: Vec<String> = Vec::new();
            for &n in stmt {
                let mut f = String::from("[\"n\",");
                push_string(&mut f, self.kind(n));
                f.push(']');
                parts.push(f);
            }
            let value = if parts.len() == 1 {
                parts.pop().unwrap()
            } else {
                format!("[\"m\",[{}]]", parts.join(","))
            };
            self.lexer_event(b'x', line, &[], &value, false);
            return;
        }
        let first_kind = self.kind(stmt[0]);
        if first_kind == "return" {
            let value = self.cs_recovered_form(&stmt[1..]);
            self.lexer_event(b'r', line, &[], &value, false);
            return;
        }
        if matches!(
            first_kind,
            "if" | "while" | "for" | "foreach" | "switch" | "catch" | "using" | "lock" | "fixed"
        ) {
            let rest = &stmt[1..];
            let inner = if rest.first().is_some_and(|&n| self.kind(n) == "(")
                && rest.last().is_some_and(|&n| self.kind(n) == ")")
                && rest.len() >= 2
            {
                &rest[1..rest.len() - 1]
            } else {
                rest
            };
            let value = self.cs_recovered_form(inner);
            if value != "0" && !value.is_empty() {
                self.lexer_event(b'x', line, &[], &value, false);
            }
            return;
        }
        let mut p_depth = 0i32;
        let mut b_depth = 0i32;
        let mut eq_at = None;
        for (i, &n) in stmt.iter().enumerate() {
            match self.kind(n) {
                "(" | "[" => p_depth += 1,
                ")" | "]" => p_depth = (p_depth - 1).max(0),
                "{" => b_depth += 1,
                "}" => b_depth = (b_depth - 1).max(0),
                "=" | "+=" | "-=" | "*=" | "/=" | "%=" | "&=" | "|=" | "^=" | "<<=" | ">>=" | "??="
                    if p_depth == 0 && b_depth == 0 =>
                {
                    eq_at = Some(i);
                    break;
                }
                _ => {}
            }
        }
        if let Some(at) = eq_at {
            if at > 0 {
                let targets = self.cs_recovered_targets(&stmt[..at]);
                if !targets.is_empty() {
                    let value = self.cs_recovered_form(&stmt[at + 1..]);
                    let weak = self.kind(stmt[at]) != "="
                        || stmt[..at].last().is_some_and(|&n| {
                            matches!(self.kind(n), "]" | "bracketed_argument_list" | "element_access")
                        });
                    self.lexer_event(b'a', line, &targets, &value, weak);
                    return;
                }
            }
        }
        // A class/struct/interface/enum/record header stranded in an ERROR node
        // still declares a type symbol for the one-pass reader.
        if let Some(at) = stmt
            .iter()
            .position(|&n| matches!(self.kind(n), "class" | "struct" | "interface" | "enum" | "record"))
        {
            if stmt[..at].iter().all(|&n| {
                matches!(
                    self.kind(n),
                    "public" | "private" | "protected" | "internal" | "static" | "sealed"
                        | "abstract" | "partial" | "new" | "readonly" | "ref" | "file"
                )
            }) {
                if let Some(&name_node) = stmt.get(at + 1) {
                    if let Some(name) = self.cs_leaf_ident(name_node) {
                        if !self
                            .facts
                            .symbols
                            .iter()
                            .any(|s| s.name == name && s.line == line && s.kind == KIND_CLASS)
                        {
                            let owner = self.frame().class.clone();
                            self.add_symbol(name, owner, KIND_CLASS, line, Vec::new());
                        }
                    }
                }
            }
        }
        let value = self.cs_recovered_form(stmt);
        if value != "0" && !value.is_empty() {
            self.lexer_event(b'x', line, &[], &value, false);
        }
    }

    fn cs_recovered_targets(&self, mut lhs: &[u32]) -> Vec<String> {
        // `Inner[key] = value` / `this[index] = value`: strip trailing `[...]`
        // subscripts so the target is the receiver, not the index expression.
        while let Some(&last) = lhs.last() {
            if self.kind(last) == "bracketed_argument_list" {
                lhs = &lhs[..lhs.len() - 1];
                continue;
            }
            if self.kind(last) != "]" {
                break;
            }
            let mut depth = 0i32;
            let mut open = None;
            for (i, &n) in lhs.iter().enumerate().rev() {
                match self.kind(n) {
                    "]" => depth += 1,
                    "[" => {
                        depth -= 1;
                        if depth == 0 {
                            open = Some(i);
                            break;
                        }
                    }
                    _ => {}
                }
            }
            let Some(i) = open else { break };
            lhs = &lhs[..i];
        }
        if lhs.len() == 1 && self.kind(lhs[0]) == "element_access" {
            return self.assignment_targets(lhs[0]);
        }
        // `var (a, b) = ...` / `(a, b) = ...`: extract every binder in the tuple.
        if lhs.last().is_some_and(|&n| self.kind(n) == ")") {
            let mut depth = 0i32;
            let mut open = None;
            for (i, &n) in lhs.iter().enumerate().rev() {
                match self.kind(n) {
                    ")" => depth += 1,
                    "(" => {
                        depth -= 1;
                        if depth == 0 {
                            open = Some(i);
                            break;
                        }
                    }
                    _ => {}
                }
            }
            if let Some(i) = open {
                if i == 0 || (i == 1 && matches!(self.kind(lhs[0]), "var" | "ref")) {
                    let inner = &lhs[i + 1..lhs.len() - 1];
                    let mut out = Vec::new();
                    let mut start = 0usize;
                    let mut p = 0i32;
                    for (j, &n) in inner.iter().enumerate() {
                        match self.kind(n) {
                            "(" | "[" | "<" => p += 1,
                            ")" | "]" | ">" => p = (p - 1).max(0),
                            "," if p == 0 => {
                                out.extend(self.cs_recovered_targets(&inner[start..j]));
                                start = j + 1;
                            }
                            _ => {}
                        }
                    }
                    if start < inner.len() {
                        out.extend(self.cs_recovered_targets(&inner[start..]));
                    }
                    if !out.is_empty() {
                        return out;
                    }
                }
            }
        }
        let mut is_dotted = !lhs.is_empty();
        let mut segs: Vec<String> = Vec::new();
        for (i, &n) in lhs.iter().enumerate() {
            if i % 2 == 1 {
                if !matches!(self.kind(n), "." | "?.") {
                    is_dotted = false;
                    break;
                }
            } else if let Some(name) = self.cs_leaf_ident(n) {
                segs.push(if name == "this" { "self".to_string() } else { name });
            } else {
                is_dotted = false;
                break;
            }
        }
        if is_dotted && !segs.is_empty() && lhs.len() % 2 == 1 {
            return vec![segs.join(".")];
        }
        lhs.iter()
            .rev()
            .find_map(|&n| self.cs_leaf_ident(n))
            .map(|name| if name == "this" { "self".to_string() } else { name })
            .into_iter()
            .collect()
    }

    fn cs_leaf_ident(&self, id: u32) -> Option<String> {
        let kind = self.kind(id);
        if kind == "identifier"
            || self.kinds.soft.contains(&kind)
            || matches!(kind, "file" | "set" | "remove" | "get" | "init" | "add" | "value" | "var" | "this")
        {
            Some(self.text_string(id))
        } else {
            self.leaf_name(id)
        }
    }

    fn cs_recovered_form(&mut self, nodes: &[u32]) -> String {
        let symbol = self.frame().symbol;
        let calls_len = self.facts.symbols[symbol].calls.len();
        let mut parts: Vec<String> = Vec::new();
        let mut i = 0;
        while i < nodes.len() {
            let n = nodes[i];
            if self.node(n).first_child != NONE {
                let f = self.form(n);
                if !f.is_empty() && f != "0" {
                    parts.push(f);
                }
                i += 1;
                continue;
            }
            let kind = self.kind(n);
            if matches!(kind, "true" | "false" | "null") {
                parts.push(format!("[\"n\",\"{kind}\"]"));
                i += 1;
                continue;
            }
            if matches!(
                kind,
                "integer_literal" | "real_literal" | "string_literal" | "character_literal"
                    | "verbatim_string_literal" | "raw_string_literal"
            ) {
                parts.push("0".to_string());
                i += 1;
                continue;
            }
            if let Some(first) = self.cs_leaf_ident(n) {
                if matches!(
                    first.as_str(),
                    "var" | "await" | "out" | "ref" | "in" | "is" | "as" | "new" | "throw" | "yield"
                ) {
                    i += 1;
                    continue;
                }
                let is_new = i > 0 && self.kind(nodes[i - 1]) == "new";
                let mut segs = vec![if first == "this" { "self".to_string() } else { first }];
                let mut end = i;
                while end + 2 < nodes.len() && matches!(self.kind(nodes[end + 1]), "." | "?." | "::") {
                    if let Some(seg) = self.cs_leaf_ident(nodes[end + 2]) {
                        segs.push(seg);
                        end += 2;
                    } else {
                        break;
                    }
                }
                let mut after = end + 1;
                if after < nodes.len() && self.kind(nodes[after]) == "<" {
                    let mut depth = 0i32;
                    let mut j = after;
                    while j < nodes.len() {
                        match self.kind(nodes[j]) {
                            "<" => depth += 1,
                            ">" | ">joined" => {
                                depth -= 1;
                                if depth <= 0 {
                                    after = j + 1;
                                    break;
                                }
                            }
                            ";" | "{" | "}" | "(" => break,
                            _ => {}
                        }
                        j += 1;
                    }
                }
                if after < nodes.len() && self.kind(nodes[after]) == "(" {
                    let mut depth = 0i32;
                    let mut close = None;
                    for (j, &tok) in nodes.iter().enumerate().skip(after) {
                        match self.kind(tok) {
                            "(" => depth += 1,
                            ")" => {
                                depth -= 1;
                                if depth == 0 {
                                    close = Some(j);
                                    break;
                                }
                            }
                            _ => {}
                        }
                    }
                    if let Some(close_idx) = close {
                        let mut args: Vec<String> = Vec::new();
                        let mut arg_start = after + 1;
                        let mut p = 0i32;
                        let mut b = 0i32;
                        for j in (after + 1)..close_idx {
                            match self.kind(nodes[j]) {
                                "(" | "[" => p += 1,
                                ")" | "]" => p = (p - 1).max(0),
                                "{" => b += 1,
                                "}" => b = (b - 1).max(0),
                                "," if p == 0 && b == 0 => {
                                    args.push(self.cs_recovered_form(&nodes[arg_start..j]));
                                    arg_start = j + 1;
                                }
                                _ => {}
                            }
                        }
                        if arg_start < close_idx {
                            args.push(self.cs_recovered_form(&nodes[arg_start..close_idx]));
                        }
                        let recv = if !is_new && segs.len() > 1 {
                            let recv_name = segs[..segs.len() - 1].join(".");
                            let mut r = String::from("[\"n\",");
                            push_string(&mut r, &recv_name);
                            r.push(']');
                            r
                        } else {
                            "0".to_string()
                        };
                        let call_name = segs.join(".");
                        let call_line = self.line(nodes[end]);
                        let call_idx = self.facts.symbols[symbol]
                            .calls
                            .iter()
                            .position(|c| c.line == call_line && c.path == call_name)
                            .unwrap_or(0);
                        parts.push(format!("[\"c\",{call_idx},{recv},[{}]]", args.join(",")));
                        i = close_idx + 1;
                        continue;
                    }
                }
                let name = segs.join(".");
                let mut f = String::from("[\"n\",");
                push_string(&mut f, &name);
                f.push(']');
                parts.push(f);
                i = end + 1;
                continue;
            }
            i += 1;
        }
        self.facts.symbols[symbol].calls.truncate(calls_len);
        // Drop bare `0` literals when combined with names/calls in an expression,
        // matching how `form` omits constants inside merges, while keeping `0`
        // when it is the sole value (e.g. a call argument or `return 0;`).
        if parts.len() > 1 && parts.iter().any(|p| p != "0") {
            parts.retain(|p| p != "0");
        }
        match parts.len() {
            0 => "0".to_string(),
            1 => parts.pop().unwrap(),
            _ => format!("[\"m\",[{}]]", parts.join(",")),
        }
    }

    pub(crate) fn push_call(&mut self, path: String, line: u32) -> usize {
        let symbol = self.frame().symbol;
        let calls = &mut self.facts.symbols[symbol].calls;
        calls.push(Call { path, line });
        calls.len() - 1
    }


    /// `new T { Name = value, ... }`: the one-pass reader writes one `a` event for
    /// the initialiser, on its first member's line, targeting that member. The
    /// other members are folded into its value as names, so a later member is
    /// not written on a line of its own. The CST read the initialiser for calls
    /// alone and dropped that line, which left every `new T { ... }` (Avalonia's
    /// `FilePickerFileTypes`, 20+ rows in one corpus) without the event.
    pub(crate) fn cs_initializer_first_member(&mut self, id: u32) {
        let children = self.children(id);
        let mut members: Vec<(u32, u32)> = Vec::new();
        let mut at = 0;
        while at < children.len() {
            if self.kind(children[at]) == "identifier" {
                if let Some(&value) = children[at + 1..].iter().find(|&&child| self.kind(child) != "=") {
                    members.push((children[at], value));
                    at = children.iter().position(|&child| child == value).unwrap_or(at) + 1;
                    continue;
                }
            }
            at += 1;
        }
        let Some(&(name_node, value_node)) = members.first() else {
            return;
        };
        let name = self.text_string(name_node);
        let line = self.line(name_node);
        let value = if members.len() == 1 {
            self.cs_member_value(value_node)
        } else {
            // The later members, as the lexer folds them: a number is only its
            // member's name, anything else is the name merged with its value, so
            // every name and keyword literal the lexer read is an atom here too.
            let mut parts = vec![self.cs_member_value(value_node)];
            for &(later_name, later_value) in &members[1..] {
                let later = self.text_string(later_name);
                // A member name is source text, not a name the grammar vouched
                // for: it goes through the JSON string writer like any other.
                let mut name = String::from("[\"n\",");
                push_string(&mut name, &later);
                name.push(']');
                if self.kind(later_value).ends_with("integer_literal") {
                    parts.push(name);
                } else {
                    let value = self.cs_member_value(later_value);
                    parts.push(format!("[\"m\",[{name},{value}]]"));
                }
            }
            format!("[\"t\",[{}]]", parts.join(","))
        };
        self.lexer_event(b'a', line, &[name], &value, false);
        // The one-pass reader binds every member to the class it constructs, as
        // it does a declaration (`var Background = SolidColorBrush`), so each
        // member gets the same binding.
        for (name_node, value_node) in members {
            let name = self.text_string(name_node);
            self.cs_bind_constructed(name, value_node);
        }
    }

    /// The value of one initialiser member: a keyword literal is a name to the
    /// one-pass reader, as in a declaration's initialiser, and anything else is
    /// its own form (a constant when the form is empty). The calls the form
    /// reads are already facts of the object-initialiser walk, so they are
    /// taken back out of the call table: the form is only the value's shape.
    fn cs_member_value(&mut self, value_node: u32) -> String {
        match self.kind(value_node) {
            kind @ ("true" | "false" | "null") => format!("[\"n\",\"{kind}\"]"),
            _ => {
                let symbol = self.frame().symbol;
                let calls = self.facts.symbols[symbol].calls.len();
                let form = self.form(value_node);
                self.facts.symbols[symbol].calls.truncate(calls);
                if form.is_empty() { "0".to_string() } else { form }
            }
        }
    }

    // -- enter / leave ------------------------------------------------------



    fn tcl_eval_words(&mut self, words: &[(u32, String)], cmd_line: u32, depth: usize) -> String {
        if words.is_empty() || depth > 24 {
            return String::new();
        }
        // Handle nested `proc name args body` (skip dynamic `proc $name ...` so it evaluates as a command)
        if words[0].1 == "proc" && words.len() >= 2 && !words[1].1.starts_with('$') {
            let args_braced = words.get(2).is_some_and(|w| w.1.starts_with('{'));
            let args_has_nested = words
                .get(2)
                .is_some_and(|w| w.1.len() >= 2 && w.1.starts_with('{') && w.1[1..w.1.len() - 1].contains('{'));
            let body_braced = words.len() >= 4 && words.last().is_some_and(|w| w.1.starts_with('{'));
            if !args_braced || !body_braced || args_has_nested {
                if words[1].1.starts_with("::") {
                    let cname = Self::tcl_clean_name(&words[1].1);
                    if !cname.is_empty() {
                        self.push_call(format!("proc.{cname}"), cmd_line);
                    }
                } else if !args_braced {
                    let cname = Self::tcl_clean_name(&words[1].1);
                    if !cname.is_empty() {
                        self.push_call(cname, cmd_line);
                    }
                }
                self.push_call("proc".to_string(), cmd_line);
            }
            if args_has_nested {
                if let Some((aline, raw_args)) = words.get(2) {
                    if raw_args.starts_with('{') && raw_args.ends_with('}') && raw_args.len() >= 2 {
                        self.tcl_scan_script(&raw_args[1..raw_args.len() - 1], *aline, depth + 1);
                    }
                }
            }
            let raw_name = words[1].1.trim_matches(|c| c == '{' || c == '}');
            let sym_name = Self::tcl_clean_name(raw_name);
            if !sym_name.is_empty() {
                let sym = self.add_symbol(sym_name, String::new(), KIND_FUNCTION, cmd_line, Vec::new());
                self.stack.push(Frame {
                    node: 0,
                    symbol: sym,
                    class: String::new(),
                    receiver: String::new(),
                    container: false,
                    defines: Some(sym),
                });
                if let Some((bline, body)) = words.last() {
                    if words.len() >= 4 && body.starts_with('{') && body.ends_with('}') && body.len() >= 2 {
                        let inner = &body[1..body.len() - 1];
                        self.tcl_scan_script(inner, *bline, depth + 1);
                    }
                }
                self.stack.pop();
                return String::new();
            }
        }
        // Scan braced_word bodies recursively
        // Tuple: (wline, ident_opt, form_str, is_value_token)
        // Only plain words, quoted strings, and $variables are value tokens that trigger juxtaposed command_calls
        // Pre-split bare words containing inline `$var` / `${var}tail` substitutions
        // (e.g. `::ns::_$x`, `_$cmd`, `\x00$v`, `${name}::${type}Attr`) or single-colon
        // names (`file:counter`) to match how the reference lexer tokenizes them.
        let mut expanded: Vec<(u32, String)> = Vec::with_capacity(words.len());
        for (wline, w) in words {
            let w_owned;
            let w = if let Some(stripped) = w.strip_prefix("{*}") {
                if !stripped.is_empty() {
                    w_owned = stripped.to_string();
                    &w_owned
                } else {
                    w
                }
            } else {
                w
            };
            if w.starts_with('"') && !w.ends_with('"') && w.len() > 2 {
                if let Some(rel) = w[1..].find('"') {
                    let end = rel + 1;
                    expanded.push((*wline, w[..=end].to_string()));
                    if end + 1 < w.len() {
                        expanded.push((*wline, w[end + 1..].to_string()));
                    }
                    continue;
                }
            }
            if w.starts_with("::") {
                if let Some(ppos) = w.find('(') {
                    if ppos > 2 {
                        expanded.push((*wline, w[..ppos].to_string()));
                        expanded.push((*wline, w[ppos..].to_string()));
                        continue;
                    }
                }
            }
            if !w.starts_with('{')
                && !w.starts_with('"')
                && !w.starts_with('[')
            {
                // Split words with an embedded/trailing `"` (e.g. `Baseline"`, `no":"yes"}]`, `%M"]`, `$param"]`)
                // resulting from nested quotes inside `[...]` inside `"..."` into prefix + quoted tail.
                if let Some(qpos) = w.find('"') {
                    if qpos > 0 {
                        expanded.push((*wline, w[..qpos].to_string()));
                        expanded.push((*wline, "\"\"".to_string()));
                        continue;
                    }
                }
                // Split `prefix$arr(idx)` at `$` when `$` precedes `(` (e.g. `keyset$keysets(ndx)`).
                if let (Some(dpos), Some(ppos)) = (w.find('$'), w.find('(')) {
                    if dpos > 0 && dpos < ppos {
                        expanded.push((*wline, w[..dpos].to_string()));
                        expanded.push((*wline, w[dpos..].to_string()));
                        continue;
                    }
                }
            }
            if !w.starts_with('{')
                && !w.starts_with('"')
                && !w.starts_with('[')
                && !w.contains('(')
            {
                if w.contains('$') {
                    let mut rest = w.as_str();
                    while !rest.is_empty() {
                        if rest.starts_with("${") {
                            if let Some(end) = rest.find('}') {
                                expanded.push((*wline, rest[..=end].to_string()));
                                rest = &rest[end + 1..];
                                continue;
                            }
                        } else if rest.starts_with('$') {
                            let rb = rest.as_bytes();
                            let mut k = 1usize;
                            while k < rb.len() && (rb[k].is_ascii_alphanumeric() || rb[k] == b'_' || rb[k] == b':') {
                                k += 1;
                            }
                            if k < rb.len() && rb[k] == b'$' {
                                expanded.push((*wline, rest[..k].to_string()));
                                rest = &rest[k..];
                                continue;
                            }
                            expanded.push((*wline, rest.to_string()));
                            break;
                        }
                        if let Some(dpos) = rest.find('$') {
                            if dpos > 0 {
                                expanded.push((*wline, rest[..dpos].to_string()));
                                rest = &rest[dpos..];
                                continue;
                            }
                        }
                        expanded.push((*wline, rest.to_string()));
                        break;
                    }
                    continue;
                }
                // Single-colon bareword like `file:counter` (not `::` namespace separator)
                if !w.contains("::") && w.contains(':') {
                    for part in w.split(':') {
                        if !part.is_empty() {
                            expanded.push((*wline, part.to_string()));
                        }
                    }
                    continue;
                }
            }
            expanded.push((*wline, w.clone()));
        }
        let mut word_forms: Vec<(u32, Option<String>, String, bool)> = Vec::new();
        for (wline, w) in &expanded {
            if w.starts_with('{') && w.ends_with('}') && w.len() >= 2 {
                let inner = &w[1..w.len() - 1];
                self.tcl_scan_script(inner, *wline, depth + 1);
                let bform = if !inner.contains('\n') {
                    let bsegs: Vec<String> = inner
                        .split(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != ':')
                        .map(|s| Self::tcl_clean_name(s))
                        .filter(|s| Self::tcl_is_ident(s))
                        .collect();
                    if bsegs.is_empty() {
                        "0".to_string()
                    } else if bsegs.len() == 1 {
                        let mut n = String::from("[\"n\",");
                        push_string(&mut n, &bsegs[0]);
                        n.push(']');
                        n
                    } else {
                        let mut parts: Vec<String> = bsegs
                            .iter()
                            .map(|s| {
                                let mut n = String::from("[\"n\",");
                                push_string(&mut n, s);
                                n.push(']');
                                n
                            })
                            .collect();
                        if inner.contains('[') && inner.contains(']') {
                            if let (Some(lb), Some(rb)) = (inner.find('['), inner.rfind(']')) {
                                if rb > lb + 1 {
                                    let sub = &inner[lb + 1..rb];
                                    for (sline, swords) in Self::tcl_tokenize_commands(sub, *wline) {
                                        let sf = self.tcl_eval_words(&swords, sline, depth + 1);
                                        if !sf.is_empty() && sf != "0" {
                                            parts.push(format!("[\"t\",[{sf}]]"));
                                        }
                                    }
                                }
                            }
                        }
                        format!("[\"m\",[{}]]", parts.join(","))
                    }
                } else {
                    "0".to_string()
                };
                word_forms.push((*wline, None, bform, false));
            } else if w.starts_with('[') && w.ends_with(']') && w.len() >= 2 {
                let inner = &w[1..w.len() - 1];
                let sub_cmds = Self::tcl_tokenize_commands(inner, *wline);
                let mut last_form = "0".to_string();
                for (sline, swords) in sub_cmds {
                    let f = self.tcl_eval_words(&swords, sline, depth + 1);
                    if !f.is_empty() {
                        last_form = f;
                    }
                }
                word_forms.push((*wline, None, format!("[\"t\",[{last_form}]]"), false));
            } else if w.starts_with('"') && w.ends_with('"') && w.len() >= 2 {
                // Scan any [...] inside quoted string
                let inner = &w[1..w.len() - 1];
                let ib = inner.as_bytes();
                let mut j = 0;
                let mut cur_line = *wline;
                while j < ib.len() {
                    if ib[j] == b'\\' && j + 1 < ib.len() {
                        if ib[j + 1] == b'\n' {
                            cur_line += 1;
                        }
                        j += 2;
                        continue;
                    }
                    if ib[j] == b'\n' {
                        cur_line += 1;
                    } else if ib[j] == b'[' {
                        let bstart = j + 1;
                        let bline = cur_line;
                        let mut d = 1usize;
                        j += 1;
                        while j < ib.len() && d > 0 {
                            if ib[j] == b'\\' && j + 1 < ib.len() {
                                if ib[j + 1] == b'\n' {
                                    cur_line += 1;
                                }
                                j += 2;
                                continue;
                            }
                            if ib[j] == b'\n' {
                                cur_line += 1;
                            } else if ib[j] == b'[' {
                                d += 1;
                            } else if ib[j] == b']' {
                                d -= 1;
                                if d == 0 {
                                    let sub = &inner[bstart..j];
                                    for (sline, swords) in Self::tcl_tokenize_commands(sub, bline) {
                                        let _ = self.tcl_eval_words(&swords, sline, depth + 1);
                                    }
                                    // Reference lexer closes the outer "..." at the first unescaped `"`
                                    // inside `[...]` and tokenizes the interior of inner `"..."` spans as code.
                                    let sb = sub.as_bytes();
                                    let mut qk = 0usize;
                                    let mut ql = bline;
                                    while qk < sb.len() {
                                        if sb[qk] == b'\\' && qk + 1 < sb.len() {
                                            if sb[qk + 1] == b'\n' { ql += 1; }
                                            qk += 2;
                                            continue;
                                        }
                                        if sb[qk] == b'\n' {
                                            ql += 1;
                                            qk += 1;
                                            continue;
                                        }
                                        if sb[qk] == b'"' {
                                            let qs = qk + 1;
                                            let qsl = ql;
                                            qk += 1;
                                            while qk < sb.len() && sb[qk] != b'"' {
                                                if sb[qk] == b'\\' && qk + 1 < sb.len() {
                                                    if sb[qk + 1] == b'\n' { ql += 1; }
                                                    qk += 2;
                                                    continue;
                                                }
                                                if sb[qk] == b'\n' { ql += 1; }
                                                qk += 1;
                                            }
                                            if qk < sb.len() && sb[qk] == b'"' && qk > qs {
                                                let qinner = &sub[qs..qk];
                                                self.tcl_scan_script(qinner, qsl, depth + 1);
                                                if let Some(last_id) = qinner
                                                    .rsplit(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != ':')
                                                    .find(|t| !t.is_empty())
                                                {
                                                    let cid = Self::tcl_clean_name(last_id);
                                                    if Self::tcl_is_ident(&cid) {
                                                        self.push_call(cid, qsl);
                                                    }
                                                }
                                                qk += 1;
                                            }
                                            continue;
                                        }
                                        qk += 1;
                                    }
                                }
                            }
                            j += 1;
                        }
                        continue;
                    }
                    j += 1;
                }
                // Also extract $var interpolations inside quoted_word
                let mut qvars: Vec<String> = Vec::new();
                let mut qj = 0;
                while qj < ib.len() {
                    if ib[qj] == b'\\' && qj + 1 < ib.len() {
                        qj += 2;
                        continue;
                    }
                    if ib[qj] == b'$' {
                        let rest = &inner[qj..];
                        if let Some(vn) = Self::tcl_var_name(rest) {
                            let mut n = String::from("[\"n\",");
                            push_string(&mut n, &vn);
                            n.push(']');
                            qvars.push(n);
                        }
                    }
                    qj += 1;
                }
                let qform = if qvars.is_empty() {
                    "0".to_string()
                } else if qvars.len() == 1 {
                    qvars.remove(0)
                } else {
                    format!("[\"m\",[{}]]", qvars.join(","))
                };
                word_forms.push((*wline, None, qform, true));
            } else if let Some(vname) = Self::tcl_var_name(w) {
                if let Some((_, rest)) = w.split_once('(') {
                    // Emit calls for any `ident(` inside expressions starting with `$`
                    // like `$v/double($vref)` or `$a+abs($b)` (as well as `$arr(key)`).
                    let wb = w.as_bytes();
                    let mut k = 0usize;
                    let mut pushed_any = false;
                    let mut first_cid = 0usize;
                    while k < wb.len() {
                        if wb[k].is_ascii_alphabetic() || wb[k] == b'_' || wb[k] == b':' {
                            let start = k;
                            while k < wb.len() && (wb[k].is_ascii_alphanumeric() || wb[k] == b'_' || wb[k] == b':') {
                                k += 1;
                            }
                            if k < wb.len() && wb[k] == b'(' {
                                let cn = Self::tcl_clean_name(&w[start..k]);
                                if Self::tcl_is_ident(&cn) {
                                    let c_id = self.push_call(cn, *wline);
                                    if !pushed_any {
                                        first_cid = c_id;
                                        pushed_any = true;
                                    }
                                }
                            }
                            continue;
                        }
                        k += 1;
                    }
                    let cid = if pushed_any { first_cid } else { self.push_call(vname.clone(), *wline) };
                    let inner = rest.trim_end_matches(')');
                    let isegs: Vec<String> = inner
                        .split(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != ':')
                        .map(|s| Self::tcl_clean_name(s))
                        .filter(|s| Self::tcl_is_ident(s))
                        .collect();
                    let arg_form = if isegs.is_empty() {
                        "0".to_string()
                    } else if isegs.len() == 1 {
                        let mut an = String::from("[\"n\",");
                        push_string(&mut an, &isegs[0]);
                        an.push(']');
                        an
                    } else {
                        let parts: Vec<String> = isegs
                            .iter()
                            .map(|s| {
                                let mut an = String::from("[\"n\",");
                                push_string(&mut an, s);
                                an.push(']');
                                an
                            })
                            .collect();
                        format!("[\"m\",[{}]]", parts.join(","))
                    };
                    let form = format!("[\"c\",{cid},0,[{arg_form}]]");
                    word_forms.push((*wline, None, form, true));
                } else {
                    let full_vname = if w.starts_with('$') && w.contains('.') {
                        let stripped = w.trim_start_matches('$');
                        let cleaned = Self::tcl_clean_name(stripped);
                        if !cleaned.is_empty() && cleaned.split('.').all(|seg| Self::tcl_is_ident(seg)) {
                            cleaned
                        } else {
                            vname
                        }
                    } else {
                        vname
                    };
                    let mut n = String::from("[\"n\",");
                    push_string(&mut n, &full_vname);
                    n.push(']');
                    word_forms.push((*wline, Some(full_vname), n, true));
                }
            } else if w.starts_with("::") {
                let clean = Self::tcl_clean_name(w);
                if Self::tcl_is_ident(&clean) {
                    // Join leading ::name to previous identifier with '.' as reference lexer does
                    if let Some(prev) = word_forms.last_mut() {
                        if let Some(ref mut prev_id) = prev.1 {
                            prev_id.push('.');
                            prev_id.push_str(&clean);
                            let mut n = String::from("[\"n\",");
                            push_string(&mut n, prev_id);
                            n.push(']');
                            prev.2 = n;
                            continue;
                        }
                    }
                    let mut n = String::from("[\"n\",");
                    push_string(&mut n, &clean);
                    n.push(']');
                    word_forms.push((*wline, Some(clean), n, true));
                } else {
                    word_forms.push((*wline, None, "0".to_string(), false));
                }
            } else {
                // Handle array elements & parenthesized expr calls like env(FOO),
                // int(rand()*62), ($end-$begin)/double($nosteps), Tcl_GetAssocData(...)
                if w.contains('(') {
                    let wb = w.as_bytes();
                    let mut k = 0usize;
                    let mut first_call: Option<(String, String)> = None;
                    let mut call_forms: Vec<String> = Vec::new();
                    while k < wb.len() {
                        if wb[k].is_ascii_alphabetic() || wb[k] == b'_' || wb[k] == b':' {
                            let start = k;
                            while k < wb.len() && (wb[k].is_ascii_alphanumeric() || wb[k] == b'_' || wb[k] == b':') {
                                k += 1;
                            }
                            if k < wb.len() && wb[k] == b'(' {
                                let raw_name = &w[start..k];
                                let clean = Self::tcl_clean_name(raw_name);
                                if Self::tcl_is_ident(&clean) {
                                    let cid = self.push_call(clean.clone(), *wline);
                                    // Find matching close paren for arg preview
                                    let mut d = 1usize;
                                    let mut end = k + 1;
                                    while end < wb.len() && d > 0 {
                                        if wb[end] == b'(' { d += 1; } else if wb[end] == b')' { d -= 1; }
                                        end += 1;
                                    }
                                    let inner = if end > k + 1 && d == 0 { &w[k + 1..end - 1] } else { "" };
                                    let arg_form = if let Some(vn) = Self::tcl_var_name(inner) {
                                        let mut an = String::from("[\"n\",");
                                        push_string(&mut an, &vn);
                                        an.push(']');
                                        an
                                    } else {
                                        let ic = Self::tcl_clean_name(inner);
                                        if Self::tcl_is_ident(&ic) {
                                            let mut an = String::from("[\"n\",");
                                            push_string(&mut an, &ic);
                                            an.push(']');
                                            an
                                        } else {
                                            "0".to_string()
                                        }
                                    };
                                    let f = format!("[\"c\",{cid},0,[{arg_form}]]");
                                    if first_call.is_none() {
                                        first_call = Some((clean, f.clone()));
                                    }
                                    call_forms.push(f);
                                }
                            }
                            continue;
                        }
                        k += 1;
                    }
                    if let Some((_clean, _)) = first_call {
                        let form = if call_forms.len() == 1 {
                            call_forms.remove(0)
                        } else {
                            format!("[\"m\",[{}]]", call_forms.join(","))
                        };
                        word_forms.push((*wline, None, form, true));
                    } else {
                        let tail_id = w.rsplit(')').next().and_then(|t| {
                            let s = t.rsplit(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != ':').next().unwrap_or("");
                            let c = Self::tcl_clean_name(s);
                            if Self::tcl_is_ident(&c) { Some(c) } else { None }
                        });
                        word_forms.push((*wline, tail_id, "0".to_string(), w.starts_with('(')));
                    }
                } else {
                    // Handle -flag, hyphenated words (amazon-s3), and slash/dot paths (tcl/httpd)
                    let is_flag = w.starts_with('-') && w.len() > 1 && w.as_bytes()[1].is_ascii_alphabetic();
                    let raw_tail = w.rsplit('-').next().unwrap_or(w);
                    let clean = Self::tcl_clean_name(raw_tail);
                    // Extract all identifier segments so hyphen/slash words never lose names
                    let segs: Vec<String> = w
                        .split(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != ':')
                        .map(|s| Self::tcl_clean_name(s))
                        .filter(|s| Self::tcl_is_ident(s))
                        .collect();
                    let seg_form = if segs.is_empty() {
                        "0".to_string()
                    } else if segs.len() == 1 {
                        let mut n = String::from("[\"n\",");
                        push_string(&mut n, &segs[0]);
                        n.push(']');
                        n
                    } else {
                        let parts: Vec<String> = segs
                            .iter()
                            .map(|s| {
                                let mut n = String::from("[\"n\",");
                                push_string(&mut n, s);
                                n.push(']');
                                n
                            })
                            .collect();
                        format!("[\"m\",[{}]]", parts.join(","))
                    };
                    const TCL_NOISE: &[&str] = &[
                        "await", "yield", "new", "not", "typeof", "delete", "void", "throw", "raise", "async",
                        "lambda", "in", "is", "and", "or", "if", "else", "for", "of", "as", "then", "do",
                        "instanceof", "sizeof", "return", "my", "local", "let", "var", "const", "final",
                        "mut", "ref", "unsafe", "defer", "go", "our", "pub",
                    ];
                    let tail_ident = if Self::tcl_is_ident(&clean) {
                        Some(clean.clone())
                    } else if w.as_bytes().last().is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_') {
                        segs.last().cloned()
                    } else {
                        None
                    };
                    if !is_flag && tail_ident.as_deref().is_some_and(|t| TCL_NOISE.contains(&t)) {
                        // Reference lexer skips NOISE words and does not trigger juxtaposed calls on preceding words
                        word_forms.push((*wline, None, "0".to_string(), false));
                    } else if let Some(ident) = tail_ident {
                        let ident = if ident == "this" { "self".to_string() } else { ident };
                        // A -flag or %d / \n starts with an operator byte so it does NOT trigger a call on the preceding word,
                        // but its trailing ident CAN open a juxtaposed call on the following word.
                        let is_val = !is_flag && w.bytes().next().is_some_and(|b| b.is_ascii_alphanumeric() || b == b'_');
                        word_forms.push((*wline, Some(ident), seg_form, is_val));
                    } else {
                        let is_val = !is_flag
                            && (w.bytes().next().is_some_and(|b| b.is_ascii_alphanumeric() || b == b'_')
                                || (w.starts_with('@') && !segs.is_empty()));
                        word_forms.push((*wline, None, seg_form, is_val));
                    }
                }
            }
        }
        // Emit x-events for continuation-line words (wline != cmd_line)
        let mut cont_line: u32 = 0;
        let mut cont_parts: Vec<String> = Vec::new();
        for &(wline, _, ref form_str, _) in &word_forms {
            if wline != cmd_line && form_str != "0" && !form_str.is_empty() {
                if cont_line != 0 && wline != cont_line && !cont_parts.is_empty() {
                    let v = if cont_parts.len() == 1 {
                        cont_parts.remove(0)
                    } else {
                        format!("[\"m\",[{}]]", cont_parts.join(","))
                    };
                    self.lexer_event(b'x', cont_line, &[], &v, false);
                    cont_parts.clear();
                }
                cont_line = wline;
                cont_parts.push(form_str.clone());
            }
        }
        if cont_line != 0 && !cont_parts.is_empty() {
            let v = if cont_parts.len() == 1 {
                cont_parts.remove(0)
            } else {
                format!("[\"m\",[{}]]", cont_parts.join(","))
            };
            self.lexer_event(b'x', cont_line, &[], &v, false);
        }
        // Right-nest command calls on the same line ONLY when followed by a value token (not { or [)
        let mut acc = String::new();
        for idx in (0..word_forms.len()).rev() {
            let (wline, ref ident_opt, ref form_str, _) = word_forms[idx];
            let next_is_val = idx + 1 < word_forms.len() && word_forms[idx + 1].3 && word_forms[idx + 1].0 == wline;
            if acc.is_empty() {
                acc = form_str.clone();
            } else if let Some(cname) = ident_opt {
                if next_is_val {
                    let cid = self.push_call(cname.clone(), wline);
                    if idx > 0 && form_str != "0" {
                        acc = format!("[\"m\",[{form_str},[\"c\",{cid},0,[{acc}]]]]");
                    } else {
                        acc = format!("[\"c\",{cid},0,[{acc}]]");
                    }
                } else {
                    let next_is_bracket = idx + 1 < word_forms.len()
                        && word_forms[idx + 1].0 == wline
                        && word_forms[idx + 1].2.starts_with("[\"t\",");
                    if next_is_bracket {
                        let _ = self.push_call(cname.clone(), wline);
                    }
                    acc = format!("[\"m\",[{form_str},{acc}]]");
                }
            } else {
                acc = format!("[\"m\",[{form_str},{acc}]]");
            }
        }
        acc
    }

    fn tcl_scan_script(&mut self, text: &str, start_line: u32, depth: usize) {
        if depth > 24 {
            return;
        }
        let cmds = Self::tcl_tokenize_commands(text, start_line);
        for (cline, words) in cmds {
            let ret_pos = words.iter().position(|w| w.1 == "return");
            if let Some(rp) = ret_pos {
                if rp == 0 {
                    let val = if words.len() > 1 {
                        self.tcl_eval_words(&words[1..], cline, depth)
                    } else {
                        "0".to_string()
                    };
                    let rv = if val.is_empty() { "0".to_string() } else { val };
                    self.lexer_event(b'r', cline, &[], &rv, false);
                } else {
                    let val = self.tcl_eval_words(&words, cline, depth);
                    if !val.is_empty() && val != "0" {
                        self.lexer_event(b'x', cline, &[], &val, false);
                    }
                    let rline = words[rp].0;
                    let rval = if rp + 1 < words.len() {
                        self.tcl_eval_words(&words[rp + 1..], rline, depth)
                    } else {
                        "0".to_string()
                    };
                    let rv = if rval.is_empty() { "0".to_string() } else { rval };
                    self.lexer_event(b'r', rline, &[], &rv, false);
                }
            } else {
                let val = self.tcl_eval_words(&words, cline, depth);
                if !val.is_empty() && val != "0" {
                    self.lexer_event(b'x', cline, &[], &val, false);
                }
                if words.iter().any(|w| w.1.starts_with('{') && w.1.ends_with('}')) {
                    let mut seg_start = 0usize;
                    for wi in 0..=words.len() {
                        if wi == words.len() || (words[wi].1.starts_with('{') && words[wi].1.ends_with('}')) {
                            if wi > seg_start {
                                let sl = words[seg_start].0;
                                let sv = self.tcl_eval_words(&words[seg_start..wi], sl, depth + 1);
                                if !sv.is_empty() && sv != "0" {
                                    self.lexer_event(b'x', sl, &[], &sv, false);
                                }
                            }
                            seg_start = wi + 1;
                        }
                    }
                }
                for (wi, (wl, w)) in words.iter().enumerate() {
                        if !w.starts_with('"') && !w.starts_with('{') && !w.starts_with('[') {
                            if let Some(ep) = w.find('=') {
                                let prev_b = if ep > 0 { w.as_bytes()[ep - 1] } else { 0 };
                                let next_b = w.as_bytes().get(ep + 1).copied().unwrap_or(0);
                                if ep > 0 && !matches!(prev_b, b'=' | b'!' | b'<' | b'>') && next_b != b'=' {
                                    let lhs_part = &w[..ep];
                                    if let Some(tseg) = lhs_part
                                        .rsplit(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != ':')
                                        .find(|t| !t.is_empty())
                                    {
                                        let t = Self::tcl_clean_name(tseg);
                                        if Self::tcl_is_ident(&t) {
                                            let rhs_str = &w[ep + 1..];
                                            let rv = if !rhs_str.is_empty() {
                                                let mut rhs_words = vec![(*wl, rhs_str.to_string())];
                                                if rhs_str.starts_with('[') && !rhs_str.ends_with(']') {
                                                    let mut joined = rhs_str.to_string();
                                                    for (_, nw) in &words[wi + 1..] {
                                                        joined.push(' ');
                                                        joined.push_str(nw);
                                                        if nw.ends_with(']') { break; }
                                                    }
                                                    rhs_words = vec![(*wl, joined)];
                                                }
                                                let r = self.tcl_eval_words(&rhs_words, *wl, depth + 1);
                                                if r.is_empty() { "0".to_string() } else { r }
                                            } else {
                                                "0".to_string()
                                            };
                                            self.lexer_event(b'a', *wl, &[t], &rv, false);
                                        }
                                    }
                                }
                            }
                        }
                    }
                    if let Some(eq_pos) = words.iter().position(|w| w.1 == "=") {
                    if eq_pos > 0 {
                        let lhs = Self::tcl_clean_name(&words[eq_pos - 1].1);
                        if Self::tcl_is_ident(&lhs) {
                            let rhs_val = if eq_pos + 1 < words.len() {
                                let v = self.tcl_eval_words(&words[eq_pos + 1..], words[eq_pos].0, depth + 1);
                                if v.is_empty() { "0".to_string() } else { v }
                            } else {
                                "0".to_string()
                            };
                            self.lexer_event(b'a', words[eq_pos].0, &[lhs], &rhs_val, false);
                        }
                    }
                }
            }
        }
    }

    fn tcl_proc_command(&mut self, id: u32) {
        let line = self.line(id);
        let children = self.children(id);
        let words: Vec<u32> = children
            .into_iter()
            .filter(|&c| !matches!(self.kind(c), "whitespace" | "comment" | "newline" | ";" | "command_end"))
            .collect();
        // words[0] is "proc", words[1] is name, last braced_word is body
        let raw_name = words.get(1).map(|&c| self.text_string(c)).unwrap_or_default();
        let sym_name = Self::tcl_clean_name(raw_name.trim_matches(|c| c == '{' || c == '}'));
        if sym_name.is_empty() {
            return;
        }
        let args_braced = words.get(2).is_some_and(|&c| self.kind(c) == "braced_word");
        let args_has_nested = words.get(2).is_some_and(|&c| {
            if self.kind(c) != "braced_word" {
                return false;
            }
            let t = self.text_string(c);
            t.len() >= 2 && t.starts_with('{') && t[1..t.len() - 1].contains('{')
        });
        let body_braced = words.len() >= 4 && words.last().is_some_and(|&c| self.kind(c) == "braced_word");
        if !args_braced || !body_braced || args_has_nested {
            if raw_name.starts_with("::") {
                self.push_call(format!("proc.{sym_name}"), line);
            } else if !args_braced {
                self.push_call(sym_name.clone(), line);
            }
            self.push_call("proc".to_string(), line);
            if !body_braced && args_braced {
                if let Some(&arg_node) = words.get(2) {
                    let raw_args = self.text_string(arg_node);
                    if raw_args.starts_with('{') && raw_args.ends_with('}') && raw_args.len() >= 2 {
                        self.tcl_scan_script(&raw_args[1..raw_args.len() - 1], self.line(arg_node), 1);
                    }
                }
            }
        }
        let sym = self.add_symbol(sym_name, String::new(), KIND_FUNCTION, line, Vec::new());
        self.stack.push(Frame {
            node: id,
            symbol: sym,
            class: String::new(),
            receiver: String::new(),
            container: false,
            defines: Some(sym),
        });
        if let Some(&body_node) = words.last() {
            if words.len() >= 4 && self.kind(body_node) == "braced_word" {
                let raw_body = self.text_string(body_node);
                if raw_body.starts_with('{') && raw_body.ends_with('}') && raw_body.len() >= 2 {
                    self.tcl_scan_script(&raw_body[1..raw_body.len() - 1], self.line(body_node), 1);
                }
            } else {
                self.push_call("proc".to_string(), line);
            }
        }
        self.stack.pop();
    }

    fn tcl_call_command(&mut self, id: u32) {
        let line = self.line(id);
        let children = self.children(id);
        let mut words: Vec<(u32, String)> = Vec::new();
        for c in children {
            let ck = self.kind(c);
            if matches!(ck, "whitespace" | "comment" | "newline" | ";" | "command_end") {
                continue;
            }
            words.push((self.line(c), self.text_string(c)));
        }
        let is_ret = words.first().is_some_and(|w| w.1 == "return");
        let val = if is_ret && words.len() > 1 {
            self.tcl_eval_words(&words[1..], line, 0)
        } else {
            self.tcl_eval_words(&words, line, 0)
        };
        if is_ret {
            let rv = if val.is_empty() { "0".to_string() } else { val };
            self.lexer_event(b'r', line, &[], &rv, false);
        } else if !val.is_empty() && val != "0" {
            self.lexer_event(b'x', line, &[], &val, false);
            if words.iter().any(|w| w.1.starts_with('{') && w.1.ends_with('}')) {
                let mut seg_start = 0usize;
                for wi in 0..=words.len() {
                    if wi == words.len() || (words[wi].1.starts_with('{') && words[wi].1.ends_with('}')) {
                        if wi > seg_start {
                            let sl = words[seg_start].0;
                            let sv = self.tcl_eval_words(&words[seg_start..wi], sl, 1);
                            if !sv.is_empty() && sv != "0" {
                                self.lexer_event(b'x', sl, &[], &sv, false);
                            }
                        }
                        seg_start = wi + 1;
                    }
                }
            }
        }
    }

    pub(crate) fn enter(&mut self, id: u32) {
        let kind = self.kind(id);
        if kind == "export_statement" {
            self.export_depth += 1;
            self.record_export_statement(id);
        }
        if self.facts.tag == "PY" {
            self.python_string_refs(id);
            self.python_property_refs(id);
        }
        if matches!(self.facts.tag.as_str(), "JS" | "TS") {
            self.js_string_refs(id);
        }
        if self.facts.tag == "RB" {
            self.ruby_string_refs(id);
        }
        if self.facts.tag == "GO" {
            self.go_string_refs(id);
        }
        if matches!(self.facts.tag.as_str(), "JAVA" | "KT") {
            self.java_string_refs(id);
        }
        // An enum case is a member of its enum: it has an owner and a name a
        // reference can be tied to. The readers below walk the members of an
        // enum as statements, so without this row `State.active` exists only
        // as text and a bare `active` resolves to nothing.
        if (self.language.name == "swift" && kind == "enum_case_declaration")
            || (self.is_rust() && kind == "enum_variant")
            || (self.is_kotlin() && kind == "enum_entry")
        {
            self.enum_variant_member(id);
        } else if self.language.name == "dart" && kind == "enum_body" {
            self.dart_enum_members(id);
        } else if matches!(self.language.name, "typescript" | "tsx") && kind == "enum_body" {
            self.ts_enum_members(id);
        }
        match kind {
            "const_item" if self.is_rust() => self.member_declaration(id),
            "const_spec" if self.facts.tag == "GO" => self.member_declaration(id),
            "field_declaration" if matches!(self.language.name, "java" | "csharp") => self.member_declaration(id),
            "property_declaration" if self.is_kotlin() && self.frame().container => self.member_declaration(id),
            "type_parameter" if self.is_rust() => self.rust_type_parameter(id),
            "property_signature" | "method_signature" | "abstract_method_signature"
            | "public_field_definition" | "field_definition" if self.facts.tag == "TS" => self.member_declaration(id),
            // A named type in a type position is a reference to it. Recorded on
            // the enclosing symbol's bases, never as a call: a type-only use
            // must not make a value symbol look called. The declaration's own
            // name was marked when its symbol opened, and a type parameter's
            // name is marked just below, so neither counts as a reference.
            // A named type in a type position is a reference to it. Recorded on
            // the enclosing symbol's bases, never as a call: a type-only use
            // must not make a value symbol look called.
            "type_annotation" | "type_arguments" | "extends_type_clause" | "implements_clause" if self.facts.tag == "TS" => {
                self.record_type_names(id)
            }
            // `foo(): Baz`: the return type sits beside the parameter list, and
            // the parameters' own types were already read as annotations.
            "method_signature" | "call_signature" if self.facts.tag == "TS" => {
                let children = self.children(id);
                let after = children
                    .iter()
                    .position(|&child| matches!(self.kind(child), "formal_parameters" | "parameters"))
                    .map_or(1, |at| at + 1);
                for &child in &children[after..] {
                    self.record_type_names(child);
                }
            }
            // `typeof v` names a value in a type position; it is a reference
            // to v, and still not a call.
            "typeof_type" | "type_query" if self.facts.tag == "TS" => self.record_type_names(id),
            // `T extends Base`: T is declared, Base is referenced. Reading the
            // whole list would count the parameter's own name.
            "type_parameters" if self.facts.tag == "TS" => {
                let params: Vec<u32> = self.children(id).into_iter().filter(|&child| self.kind(child) == "type_parameter").collect();
                // The parameter's own name is a declaration, so a later `x: T`
                // does not read it as a reference to some type T.
                for &param in &params {
                    if let Some(name) = self.children(param).into_iter().find(|&inner| matches!(self.kind(inner), "type_identifier" | "identifier")) {
                        self.declared_variants.insert(name);
                    }
                }
                for &param in &params {
                    // The parameter's own name is skipped by the collector, and
                    // every bound after it is a reference.
                    self.record_type_names(param);
                }
            }
            "assignment" if self.language.name == "python" && self.frame().container && !self.frame().class.is_empty() => {
                self.member_declaration(id)
            }
            // `name: str` and `name: str = "x"`: a class-body annotation is
            // a field, the Pydantic and dataclass shape.
            "annotated" if self.language.name == "python" && self.frame().container && !self.frame().class.is_empty() => {
                self.member_declaration(id)
            }
            _ => {}
        }
        // A member name spelled anywhere is a reference to it; the resolver
        // decides whether the owner is known. Every language reaches this
        // because a constant is declared in every one of them.
        self.note_variant_reference(id);
        if self.is_rust() && self.enter_rust(id) {
            return;
        }
        if self.facts.tag == "TCL" && kind == "proc_command" {
            self.tcl_proc_command(id);
            return;
        }
        // C, C++: the declared name lives inside a declarator, so the node
        // cannot be read off a `Def` table. `enter_c` only claims the nodes it
        // actually reads, and the generic walk keeps everything else.
        if self.is_c() && self.enter_c(id) {
            return;
        }
        // `public abstract T Create(Type objectType);` in an interface or an
        // abstract class has no body: the grammar calls it a declaration and
        // the lexer reads a call, so every abstract member of the corpus lost
        // one. Read before the definition table claims the node. An
        // expression-bodied method (`=>`) has a body and is read below instead.
        // `public delegate object ObjectConstructor<T>(params object[] args);`:
        // a delegate declaration is one header statement to the one-pass
        // reader, and the definition table claims the node before any arm can
        // read it, so every delegate declaration lost its line.
        if (kind == "method_declaration"
            && self.kinds.calls.contains(&"object_creation_expression")
            && !self
                .children(id)
                .into_iter()
                .any(|child| matches!(self.kind(child), "block" | "=>")))
            || (kind == "delegate_declaration" && self.language.name == "csharp")
        {
            let children = self.children(id);
            let named = children
                .iter()
                .copied()
                .take_while(|&child| !matches!(self.kind(child), "parameter_list" | "formal_parameters" | "type_parameters"))
                .filter(|&child| self.kind(child) == "identifier" || self.leaf_name(child).is_some())
                .last();
            if let Some(named) = named {
                let name = self.text_string(named);
                let call_line = self.line(named);
                let index = self.push_call(name, call_line);
                let mut line = self.line(id);
                if self.language.name == "csharp" {
                    if let Some(first) = children.iter().copied().find(|&child| {
                        matches!(self.kind(child), "attributes" | "attribute_section" | "attribute_list")
                    }) {
                        line = self.line(first);
                    }
                }
                let mut parts: Vec<String> = Vec::new();
                let mut attributed = false;
                // The header words run up to the parameter list, so the name and
                // the generic parameters (`MapFrom<TMember>`) reach the value the
                // way the lexer writes them; stopping at `type_parameters` lost
                // every generic abstract member's name and type parameters.
                for child in &children {
                    if matches!(self.kind(*child), "parameter_list" | "formal_parameters") {
                        break;
                    }
                    if self.language.name == "csharp"
                        && matches!(self.kind(*child), "attributes" | "attribute_section" | "attribute_list")
                    {
                        self.csharp_attributes(*child, &mut attributed, &mut parts);
                        continue;
                    }
                    for word in self.c_words_of(*child) {
                        let mut form = String::from("[\"n\",");
                        push_string(&mut form, &word);
                        form.push(']');
                        parts.push(form);
                    }
                }
                let mut args: Vec<String> = Vec::new();
                if let Some(list) = children
                    .iter()
                    .copied()
                    .find(|&child| matches!(self.kind(child), "parameter_list" | "formal_parameters"))
                {
                    for parameter in self.children(list) {
                        if self.kind(parameter) != "parameter" {
                            continue;
                        }
                        let mut p_parts: Vec<String> = Vec::new();
                        let mut p_attr = false;
                        for p_child in self.children(parameter) {
                            if self.language.name == "csharp"
                                && matches!(self.kind(p_child), "attributes" | "attribute_section" | "attribute_list")
                            {
                                self.csharp_attributes(p_child, &mut p_attr, &mut p_parts);
                                continue;
                            }
                            for word in self.c_words_of(p_child) {
                                let word = if word == "this" { "self" } else { word.as_str() };
                                let mut form = String::from("[\"n\",");
                                push_string(&mut form, word);
                                form.push(']');
                                p_parts.push(form);
                            }
                        }
                        if !p_parts.is_empty() {
                            args.push(format!("[\"m\",[{}]]", p_parts.join(",")));
                        }
                    }
                }
                let call = format!("[\"c\",{index},0,[{}]]", args.join(","));
                parts.push(call);
                for child in &children {
                    if self.kind(*child) != "type_parameter_constraints" {
                        continue;
                    }
                    for word in self.c_words_of(*child) {
                        let mut form = String::from("[\"n\",");
                        push_string(&mut form, &word);
                        form.push(']');
                        parts.push(form);
                    }
                }
                let value = format!("[\"m\",[{}]]", parts.join(","));
                self.lexer_event(b'x', line, &[], &value, false);
            }
        }
        if kind == "instance_variable_declaration" && self.facts.tag == "CR" {
            let line = self.line(id);
            let kids = self.children(id);
            let mut parts: Vec<String> = Vec::new();
            if let Some(&var_node) = kids.first() {
                let raw = self.text_string(var_node);
                let stripped = raw.trim_start_matches('@');
                if !stripped.is_empty() {
                    let mut vf = String::from("[\"n\",");
                    push_string(&mut vf, &format!("self.{stripped}"));
                    vf.push(']');
                    parts.push(vf);
                }
            }
            // Helper to format a slice of children representing a Crystal `_type`
            // (where `generic_arguments` wraps each arg in `type_argument`).
            fn emit_cr_type(w: &mut Walker, nodes: &[u32]) -> String {
                let mut out: Vec<String> = Vec::new();
                let mut i = 0usize;
                while i < nodes.len() {
                    let c = nodes[i];
                    let ck = w.kind(c);
                    if ck == "type_argument" {
                        let tkids = w.children(c);
                        let f = emit_cr_type(w, &tkids);
                        if !f.is_empty() {
                            out.push(f);
                        }
                    } else if ck == "type_path" {
                        let tname = w.text_string(c);
                        if i + 1 < nodes.len() && w.kind(nodes[i + 1]) == "generic_arguments" {
                            let idx = w.push_call(tname, w.line(c));
                            let gkids = w.children(nodes[i + 1]);
                            let mut args = Vec::new();
                            for gc in gkids {
                                if w.kind(gc) == "type_argument" {
                                    let tk = w.children(gc);
                                    let f = emit_cr_type(w, &tk);
                                    if !f.is_empty() {
                                        args.push(f);
                                    }
                                }
                            }
                            out.push(format!("[\"c\",{idx},0,[{}]]", args.join(",")));
                            i += 2;
                            continue;
                        } else if !tname.is_empty() {
                            let mut f = String::from("[\"n\",");
                            push_string(&mut f, &tname);
                            f.push(']');
                            out.push(f);
                        }
                    }
                    i += 1;
                }
                match out.len() {
                    0 => String::new(),
                    1 => out.remove(0),
                    _ => format!("[\"m\",[{}]]", out.join(",")),
                }
            }
            let type_form = emit_cr_type(self, &kids[1..]);
            if !type_form.is_empty() {
                parts.push(type_form);
            }
            if !parts.is_empty() {
                let val = if parts.len() == 1 {
                    parts.remove(0)
                } else {
                    format!("[\"m\",[{}]]", parts.join(","))
                };
                self.lexer_event(b'x', line, &[], &val, false);
            }
            return;
        }
        if kind == "annotation_definition" && self.facts.tag == "CR" {
            let line = self.line(id);
            let idx = self.push_call("annotation".to_string(), line);
            let cname = self.children(id).into_iter().find(|&c| matches!(self.kind(c), "constant" | "scope")).map(|c| self.text_string(c)).unwrap_or_default();
            let val = if cname.is_empty() {
                format!("[\"c\",{idx},0,[]]")
            } else {
                let mut arg = String::from("[\"n\",");
                push_string(&mut arg, &cname);
                arg.push(']');
                format!("[\"c\",{idx},0,[{arg}]]")
            };
            self.lexer_event(b'x', line, &[], &val, false);
        }
        if kind == "lib_definition" && self.facts.tag == "CR" {
            let line = self.line(id);
            let idx = self.push_call("lib".to_string(), line);
            let cname = self.children(id).into_iter().find(|&c| matches!(self.kind(c), "constant" | "scope")).map(|c| self.text_string(c)).unwrap_or_default();
            let val = if cname.is_empty() {
                format!("[\"c\",{idx},0,[]]")
            } else {
                let mut arg = String::from("[\"n\",");
                push_string(&mut arg, &cname);
                arg.push(']');
                format!("[\"c\",{idx},0,[{arg}]]")
            };
            self.lexer_event(b'x', line, &[], &val, false);
        }
        if kind == "fun_declaration" && self.facts.tag == "CR" {
            let line = self.line(id);
            let idx = self.push_call("fun".to_string(), line);
            let children = self.children(id);
            let fname = children.iter().copied().find(|&c| self.kind(c) == "identifier").map(|c| self.text_string(c)).unwrap_or_default();
            let colon_pos = children.iter().position(|&c| self.kind(c) == ":");
            let ret_type = colon_pos.and_then(|pos| {
                children[pos + 1..].iter().copied().find(|&c| !self.is_layout(c))
            });
            let val = if fname.is_empty() {
                format!("[\"c\",{idx},0,[]]")
            } else if let Some(rt) = ret_type {
                let rt_text = self.text_string(rt);
                let rt_form = if !rt_text.is_empty() && rt_text.bytes().next().is_some_and(|b| b.is_ascii_alphabetic() || b == b'_') {
                    let mut rf = String::from("[\"n\",");
                    push_string(&mut rf, rt_text.trim_end_matches('*').trim());
                    rf.push(']');
                    rf
                } else {
                    let f = self.form(rt);
                    if f.is_empty() { "0".to_string() } else { f }
                };
                let mut arg = String::from("[\"k\",");
                push_string(&mut arg, &fname);
                arg.push(',');
                arg.push_str(&rt_form);
                arg.push(']');
                format!("[\"c\",{idx},0,[{arg}]]")
            } else {
                let mut arg = String::from("[\"n\",");
                push_string(&mut arg, &fname);
                arg.push(']');
                format!("[\"c\",{idx},0,[{arg}]]")
            };
            self.lexer_event(b'x', line, &[], &val, false);
            if let Some(rt) = ret_type {
                if !fname.is_empty() && self.text_string(id).trim().ends_with('*') {
                    self.lexer_event(b'a', line, &[fname], "0", false);
                }
            }
        }
        if let Some(def) = self.kinds.definitions.iter().find(|def| def.kind == kind) {
            if self.facts.tag == "GROOVY"
                && kind == "field_or_method"
                && self.child_of_kind(id, "parameter_list").is_none()
            {
                if let Some(init) = self.child_of_kind(id, "initializer") {
                    let line = self.line(id);
                    let children = self.children(id);
                    let init_pos = children.iter().position(|&c| c == init).unwrap_or(children.len());
                    let target = children[..init_pos]
                        .iter()
                        .rev()
                        .copied()
                        .find(|&c| self.kind(c) == "identifier")
                        .map(|c| self.text_string(c));
                    if let (Some(target), Some(rhs)) = (
                        target,
                        self.children(init).into_iter().find(|&c| !self.is_layout(c) && self.kind(c) != "="),
                    ) {
                        let ctor = if self.kind(rhs) == "constructor_call" {
                            Some(rhs)
                        } else if self.kind(rhs) == "call" {
                            self.children(rhs).first().copied().filter(|&c| self.kind(c) == "constructor_call")
                        } else {
                            None
                        };
                        if let Some(ctor) = ctor {
                            if let Some(t) = self.children(ctor).into_iter().find(|&c| !self.is_layout(c) && self.kind(c) != "new") {
                                let cname = if self.kind(t) == "call" {
                                    self.children(t).first().copied().and_then(|c| self.leaf_name(c))
                                } else {
                                    self.leaf_name(t)
                                };
                                if let Some(cname) = cname {
                                    self.facts.vars.push((target.clone(), cname));
                                }
                            }
                        } else if self.kind(rhs) == "call" {
                            if let Some(callee) = self.children(rhs).first().copied().and_then(|c| self.leaf_name(c)) {
                                if callee.chars().next().is_some_and(|ch| ch.is_ascii_uppercase()) {
                                    self.facts.vars.push((target.clone(), callee));
                                }
                            }
                        }
                        let val = self.form(rhs);
                        self.lexer_event(b'a', line, &[target], &val, false);
                    }
                    return;
                }
            } else {
                self.open_definition(id, def);
                if self.language.name == "csharp" && !def.container {
                    self.cs_arrow_body(id, self.line(id));
                }
                return;
            }
        }
        if self.facts.tag == "GROOVY" && kind == "annotation" {
            let line = self.line(id);
            let names: Vec<String> = self
                .children(id)
                .into_iter()
                .filter(|&c| self.kind(c) == "identifier")
                .map(|c| self.text_string(c))
                .collect();
            if !names.is_empty() {
                let full = names.join(".");
                if let Some(arg_list) = self.child_of_kind(id, "argument_list") {
                    let idx = self.push_call(full, line);
                    let args = self.arguments(arg_list);
                    self.lexer_event(b'x', line, &[], &format!("[\"c\",{idx},0,{args}]"), false);
                } else {
                    let mut val = String::from("[\"n\",");
                    push_string(&mut val, &full);
                    val.push(']');
                    self.lexer_event(b'x', line, &[], &val, false);
                }
            }
            return;
        }
        if self.has_kind(id, self.kinds.imports) {
            self.import(id);
            return;
        }
        // Go and Java write a statement where Python writes an expression and
        // JavaScript a declarator; their arms are the lexer's statement model,
        // read off the tree, and none of them is any arm below.
        match self.kinds.family {
            Family::Go => {
                self.go_enter(id);
                return;
            }
            Family::Java => {
                self.java_enter(id);
                return;
            }
            Family::Plain | Family::Js | Family::Rust => {}
        }
        match kind {
            // A field declaration is a statement to the lexer: `private readonly
            // DeserializationTracker _tracker;` is an `x` event over the whole
            // header, and nothing read the node, so every C# field an API
            // declares left an event the tree never wrote. Go has the same arm
            // in its own statement model.
            "field_declaration" | "event_field_declaration" | "event_declaration" => {
                // A field initialised with a call is an assignment to the
                // lexer; anything else is the header event.
                if !self.cs_field_assignment(id) {
                    // `private int _mask = 31;`: a field with a constant
                    // initialiser is an assignment to 0 for the lexer, and the
                    // arm wrote the header alone - no event on the line at all.
                    let children = self.children(id);
                    let assigned = children.iter().position(|&child| self.kind(child) == "=");
                    let target = assigned.and_then(|at| self.cs_decl_target(&children[..at]));
                    match (assigned, target) {
                        (Some(at), Some(name)) => {
                            // C#: the initialiser is the value. `public bool Flag
                            // = false;` is `a [Flag] n:false` to the lexer, and
                            // writing the constant `0` for every field but a call
                            // left each such field a disagreement. A keyword
                            // literal is a name to the one-pass reader, and a
                            // constant's initialiser merges the name and the
                            // constant, so the written form is the child's own.
                            // Other languages keep the constant: the model is the
                            // C# arm's, measured here, not theirs.
                            let form = if self.language.name == "csharp" {
                                let child = children[at + 1..]
                                    .iter()
                                    .copied()
                                    .find(|&c| !self.is_layout(c) && self.kind(c) != "ref");
                                let kind = child.map(|node| self.kind(node)).unwrap_or("");
                                let first_form = match kind {
                                    "true" | "false" | "null" => format!("[\"n\",\"{kind}\"]"),
                                    "" => "0".to_string(),
                                    _ => child
                                        .map(|node| self.form(node))
                                        .filter(|form| !form.is_empty() && form != "0")
                                        .unwrap_or_else(|| "0".to_string()),
                                };
                                let mut multi = vec![first_form];
                                for (idx, &c) in children.iter().enumerate() {
                                    if idx > at && self.kind(c) == "=" {
                                        if let Some(&rhs) = children[idx + 1..]
                                            .iter()
                                            .find(|&&n| !self.is_layout(n) && self.kind(n) != "ref")
                                        {
                                            let rhs_form = self.form(rhs);
                                            if let Some(t_name) = children[..idx].iter().rev().find_map(|&n| self.leaf_name(n)) {
                                                let mut tf = String::from("[\"n\",");
                                                push_string(&mut tf, &t_name);
                                                tf.push(']');
                                                let rhs_val = if rhs_form.is_empty() { "0" } else { rhs_form.as_str() };
                                                multi.push(format!("[\"m\",[{tf},{rhs_val}]]"));
                                            }
                                        }
                                    }
                                }
                                if multi.len() == 1 {
                                    multi.remove(0)
                                } else {
                                    format!("[\"t\",[{}]]", multi.join(","))
                                }
                            } else {
                                "0".to_string()
                            };
                            let line = self.line(id);
                            self.lexer_event(b'a', line, &[name], &form, false);
                        }
                        _ => {
                            self.decl_statement(id);
                            self.field_initializer_calls(id);
                        }
                    }
                }
                self.cs_declared_vars(id);
                if self.language.name == "csharp" {
                    self.cs_lambda_symbol(id);
                }
            }
            // `uint A(int hc) => hc.ToHashCode();`: an expression-bodied member
            // writes its body after the arrow, and the one-pass reader drops
            // the member header before `=>` and records only that body.
            "expression_bodied_member" if self.language.name == "csharp" => self.cs_expression_bodied_member(id),
            // `var o = JObject.Parse(text);` and `int depth = 0;` and `using var x = ...;`:
            // C# local and using declarations are assignment statements to the
            // lexer. `cs_field_assignment` handles direct calls/creations; any
            // other initialised declaration (literals, names, member reads,
            // expressions) still writes an `a` event, matching `field_declaration`.
            "local_variable_declaration" | "using_declaration"
                if self.kinds.calls.contains(&"object_creation_expression") =>
            {
                if !self.cs_field_assignment(id) {
                    let children = self.children(id);
                    let assigned = children.iter().position(|&child| self.kind(child) == "=");
                    let target = assigned.and_then(|at| self.cs_decl_target(&children[..at]));
                    match (assigned, target) {
                        (Some(at), Some(name)) => {
                            let child = children[at + 1..]
                                .iter()
                                .copied()
                                .find(|&c| !self.is_layout(c) && self.kind(c) != "ref");
                            let kind = child.map(|node| self.kind(node)).unwrap_or("");
                            let first_form = match kind {
                                "true" | "false" | "null" => format!("[\"n\",\"{kind}\"]"),
                                "" => "0".to_string(),
                                _ => child
                                    .map(|node| self.form(node))
                                    .filter(|form| !form.is_empty() && form != "0")
                                    .unwrap_or_else(|| "0".to_string()),
                            };
                            let mut multi = vec![first_form];
                            for (idx, &c) in children.iter().enumerate() {
                                if idx > at && self.kind(c) == "=" {
                                    if let Some(&rhs) = children[idx + 1..]
                                        .iter()
                                        .find(|&&n| !self.is_layout(n) && self.kind(n) != "ref")
                                    {
                                        let rhs_form = self.form(rhs);
                                        if let Some(t_name) = children[..idx].iter().rev().find_map(|&n| self.leaf_name(n)) {
                                            let mut tf = String::from("[\"n\",");
                                            push_string(&mut tf, &t_name);
                                            tf.push(']');
                                            if rhs_form == "0" || rhs_form.is_empty() {
                                                multi.push(tf);
                                            } else {
                                                multi.push(format!("[\"m\",[{tf},{rhs_form}]]"));
                                            }
                                        }
                                    }
                                }
                            }
                            let form = if multi.len() == 1 {
                                multi.remove(0)
                            } else {
                                format!("[\"t\",[{}]]", multi.join(","))
                            };
                            let line = self.line(id);
                            self.lexer_event(b'a', line, &[name], &form, false);
                        }
                        _ => {
                            self.decl_statement(id);
                            self.field_initializer_calls(id);
                        }
                    }
                }
                self.cs_declared_vars(id);
                if kind == "local_variable_declaration" {
                    self.cs_lambda_symbol(id);
                }
            }
            // `size_t n = strlen(s);`: a declaration with an initializer is one
            // statement to the lexer, and the call in it is a fact. C, C++ and
            // Objective-C declare this way on nearly every line, so nothing
            // read the node and every such call was lost.
            "declaration_statement" => self.decl_statement(id),
            // `val a = 1` in Kotlin: the lexer files an assignment to the
            // declared name, and nothing opened the property, so every
            // initialised property in a Kotlin class or object lost its line.
            // Swift spells it the same way (`let x = 1`), with the name as a
            // plain identifier instead of a `property_head`, so the arm reads
            // both.
            // C# spells a property `public int? Index { get; set; }`, which the
            // lexer reads as a declaration header and its accessors as their
            // own statements - not as the Kotlin/Swift assignment the property
            // arm writes. Dispatched by the grammar's own call kinds.
            // `public IJEnumerable<int> this[object key] { get; }`: an indexer
            // is a header statement to the lexer, with `this` spelled `self`.
            // `public static bool operator !=(V a, V b)` and conversion
            // operators are the same header statement, unless expression-bodied.
            "indexer_declaration" | "operator_declaration" | "conversion_operator_declaration" => {
                if !(self.language.name == "csharp" && self.cs_arrow_body(id, self.line(id))) {
                    self.java_header_event(id);
                }
            }
            "class_member" if self.facts.tag == "PHP" => {
                let ch = self.children(id);
                if let Some(md) = ch.iter().copied().find(|&c| self.kind(c) == "member_declaration") {
                    if let Some(pd) = self.child_of_kind(md, "property_declaration") {
                        let pchildren = self.children(pd);
                        let has_eq = pchildren.iter().any(|&c| self.kind(c) == "=");
                        let has_q = pchildren.iter().any(|&c| self.kind(c) == "?");
                        if !has_eq || has_q {
                            let line = self.line(id);
                            let mut parts = Vec::new();
                            for &c in &ch {
                                if self.kind(c) == "modifiers" {
                                    parts.extend(self.php_modifier_values(c));
                                }
                            }
                            for &c in &pchildren {
                                let ck = self.kind(c);
                                if matches!(ck, ";" | "," | "=" | "?" | "|") {
                                    continue;
                                }
                                if matches!(ck, "variable" | "variable_name") {
                                    let nm = self.text_string(c).trim_start_matches('$').to_string();
                                    if !nm.is_empty() {
                                        let mut n = String::from("[\"n\",");
                                        push_string(&mut n, &nm);
                                        n.push(']');
                                        parts.push(n);
                                    }
                                } else if matches!(ck, "true" | "false" | "null") {
                                    parts.push(format!("[\"n\",\"{ck}\"]"));
                                } else if !self.is_layout(c) {
                                    let f = self.form(c);
                                    if !f.is_empty() && f != "0" {
                                        parts.push(f);
                                    } else {
                                        let t = self.text_string(c);
                                        if !t.is_empty() && t.bytes().next().is_some_and(|b| b.is_ascii_alphabetic() || b == b'_') {
                                            let mut n = String::from("[\"n\",");
                                            push_string(&mut n, &t);
                                            n.push(']');
                                            parts.push(n);
                                        }
                                    }
                                } else {
                                    let t = self.text_string(c);
                                    if matches!(t.as_str(), "int" | "string" | "bool" | "float" | "array" | "object" | "mixed" | "callable" | "iterable" | "self" | "parent" | "static" | "void" | "never" | "null" | "true" | "false") {
                                        let mut n = String::from("[\"n\",");
                                        push_string(&mut n, &t);
                                        n.push(']');
                                        parts.push(n);
                                    }
                                }
                            }
                            if !parts.is_empty() {
                                let val = if parts.len() == 1 {
                                    parts.remove(0)
                                } else {
                                    format!("[\"m\",[{}]]", parts.join(","))
                                };
                                self.lexer_event(b'x', line, &[], &val, false);
                                self.consumed.push(pd);
                            }
                        }
                    }
                }
            }
            "property_declaration" | "const_declaration" if self.facts.tag == "PHP" => {
                if self.consumed.contains(&id) {
                    return;
                }
                let children = self.children(id);
                let line = self.line(id);
                if let Some(eq) = children.iter().position(|&c| self.kind(c) == "=") {
                    let target = children[..eq]
                        .iter()
                        .rev()
                        .copied()
                        .find(|&c| matches!(self.kind(c), "variable" | "variable_name" | "name" | "identifier"))
                        .map(|c| self.text_string(c).trim_start_matches('$').to_string())
                        .filter(|s| !s.is_empty());
                    if let Some(name) = target {
                        let rhs = children[eq + 1..].iter().copied().find(|&c| !self.is_layout(c));
                        let val = rhs
                            .map(|c| {
                                let k = self.kind(c);
                                if matches!(k, "true" | "false" | "null") {
                                    format!("[\"n\",\"{k}\"]")
                                } else {
                                    let f = self.form(c);
                                    if f.is_empty() { "0".to_string() } else { f }
                                }
                            })
                            .unwrap_or_else(|| "0".to_string());
                        self.lexer_event(b'a', line, &[name], &val, false);
                    } else {
                        self.decl_statement(id);
                    }
                } else {
                    self.decl_statement(id);
                }
            }
            "echo_statement" if self.facts.tag == "PHP" => {
                let line = self.line(id);
                let mut parts = vec!["[\"n\",\"echo\"]".to_string()];
                for c in self.children(id) {
                    let ck = self.kind(c);
                    if matches!(ck, "echo" | ";" | "," | "?>" | "<?=" ) {
                        continue;
                    }
                    if self.is_layout(c) && !matches!(ck, "string" | "encapsed_string" | "integer" | "float") {
                        continue;
                    }
                    // `echo $a = f(), "x"`: an assignment in echo's arguments is
                    // still a binding, and the shared reader never reached it.
                    if matches!(ck, "assignment" | "assignment_expression") {
                        self.assignment(c, false);
                    }
                    let f = self.form(c);
                    parts.push(if f.is_empty() { "0".to_string() } else { f });
                }
                let val = if parts.len() == 1 {
                    parts.remove(0)
                } else {
                    format!("[\"m\",[{}]]", parts.join(","))
                };
                self.lexer_event(b'x', line, &[], &val, false);
            }
            "trait_adaptation" if self.facts.tag == "PHP" => {
                self.decl_statement(id);
            }
            "property_declaration" => {
                if self.kinds.calls.contains(&"object_creation_expression") {
                    if !(self.language.name == "csharp" && self.cs_arrow_body(id, self.line(id))) {
                        self.java_header_event(id);
                    }
                } else {
                    self.kt_property(id);
                }
                // `public bool VerifyParent { get; set; } = true;`: the tail
                // after the accessors is an initialiser the lexer reads as an
                // expression statement of its own, and nothing read it, so the
                // line carried a header event and no value (C# corpus: 9 files).
                if self.facts.tag == "CS" {
                    let tail = self.children(id).into_iter().find(|&child| self.kind(child) == "property_tail");
                    let rhs: Vec<u32> = tail
                        .map(|tail| self.children(tail))
                        .unwrap_or_default()
                        .into_iter()
                        .filter(|&child| !self.is_layout(child) && self.kind(child) != "=")
                        .collect();
                    // `= new("All") { Patterns = ... }`: when the constructor and
                    // its object_initializer sit as siblings in `property_tail`,
                    // taking only the last child drops the constructor's
                    // arguments; merge them unless it is an empty `new()`.
                    let rhs_slice = if rhs.len() > 1
                        && self.kind(rhs[0]) == "implicit_creation"
                        && self.children(rhs[0]).into_iter().all(|c| {
                            self.is_layout(c)
                                || self.kind(c) == "new"
                                || (self.kind(c) == "argument_list"
                                    && !self.children(c).into_iter().any(|a| !self.is_layout(a)))
                        }) {
                        &rhs[1..]
                    } else {
                        &rhs[..]
                    };
                    if let Some(&first) = rhs_slice.first() {
                        let line = self.line(first);
                        let form = if rhs_slice.len() == 1 {
                            self.form(first)
                        } else {
                            self.merge_form(rhs_slice)
                        };
                        if form != "0" {
                            self.event(&format!("[\"x\",{line},{form}]"));
                        }
                    }
                }
            }
            // `rootProject.name = "demo"` in a .kts script: the grammar keeps
            // the line as one flat node, nothing read it, and every Gradle
            // script in the corpus lost its assignments (rootProject.name,
            // group, version: 165 rows).
            "script_statement" => self.kt_script_statement(id),
            // `package akka`: Scala's clause is the same event Kotlin's is, and
            // without it every file with a package statement lost its first
            // line.
            "package_clause" => self.kt_package(id),
            // `@throws(classOf[X])`, `@deprecated("old")`: the lexer reads an
            // annotation as a call of its name, and Scala's stdlib is covered
            // in them.
            // Swift writes its attributes with the same shape under another
            // name: `@inline(never)`, `@_spi(Formatting)`, `@_semantics(…)`.
            // Scala reads each as a call of its name; Swift does not (below).
            // Swift and Scala write attributes with this node; Python's `attribute`
            // (a dotted name like `asyncio.open_connection`) is the same kind, so an
            // unguarded arm pushed a call named after the receiver - the python fixture
            // async_worker.py reported deep-only calls asyncio|7 and item|37.
            "attribute" if matches!(self.language.name, "swift" | "scala") => {
                // A Swift attribute is a declaration marker, not a call: the
                // one-pass reader opens no call for `@MainActor`, `@State` or
                // `@available(…)` (the attribute's own name is a name, and its
                // arguments are names), so reading one as a call marked every
                // attribute-only type as used. Scala's annotations stay below.
                if self.language.name == "swift" {
                    return;
                }
                if let Some(node) = self.children(id).into_iter().find(|&child| matches!(self.kind(child), "identifier")) {
                    let name = self.text_string(node);
                    let line = self.line(id);
                    let index = self.push_call(name, line);
                    // The line is an `x` event whose value is that call, with
                    // the attribute's own arguments - `c(0;[n:never])`.
                    if let Some(list) = self
                        .children(id)
                        .into_iter()
                        .find(|&child| matches!(self.kind(child), "attribute_arguments" | "annotation_arguments"))
                    {
                        if self.children(list).iter().any(|&child| !self.is_layout(child)) {
                            let args = self.arguments(list);
                            self.event(&format!("[\"x\",{line},[\"c\",{index},0,{args}]]"));
                        }
                    }
                }
            }
            // `[MarshalAs(UnmanagedType.LPStr)]`, `[TestCase(1, 2)]`: the
            // one-pass reader has no idea an attribute section is a
            // declaration, so it files the attribute's name as a call and the
            // CST, which reads the attribute as an attribute, had no call to
            // pair it with - the largest call cluster left in C# (MarshalAs
            // alone: 111 files). The name is the section's last bare
            // identifier, so a qualified `[A.B.C]` keeps C, which is the leaf
            // the comparison pairs on.
            "attribute" if self.language.name == "csharp" => {
                let name = self
                    .children(id)
                    .into_iter()
                    .filter(|&child| self.kind(child) == "identifier")
                    .last()
                    .map(|child| self.text_string(child))
                    .unwrap_or_default();
                // `[Obsolete]` is a name to the one-pass reader and never a
                // call: only an attribute with an argument list is called.
                let arguments = self.children(id).into_iter().any(|child| {
                    matches!(self.kind(child), "attribute_arguments" | "arguments" | "argument_list")
                        && self.children(child).iter().any(|&arg| !self.is_layout(arg))
                });
                // A member whose head the one-pass reader consumes (`[Fact]
                // void Test()`) records no call for the attribute: the head
                // reader skips the section before it ever reads an expression,
                // so the attribute never takes the first index of the member's
                // call list. Members without a frame of their own (a property,
                // a field) leave the attribute to the enclosing statement,
                // which is exactly where the one-pass reader files it.
                let head_consumed = self.stack.last().is_some_and(|frame| {
                    matches!(
                        self.kind(frame.node),
                        "method_declaration" | "constructor_declaration" | "local_function_statement"
                    )
                });
                if arguments && !head_consumed && !name.is_empty() {
                    let line = self.line(id);
                    // `[Obsolete] int F()` is written on the member's header,
                    // but the attribute is the class's statement, not the
                    // member's: the one-pass reader files it while the class is
                    // open, so the call belongs to the enclosing symbol. Pushed
                    // onto the member, it took the first index and every call
                    // the method itself writes shifted by one, which changed a
                    // method's events when its attributes changed.
                    let line = self.line(id);
                    let target = self.frame().symbol;
                    if !self.facts.symbols[target]
                        .calls
                        .iter()
                        .any(|call| call.path == name && call.line == line)
                    {
                        self.facts.symbols[target].calls.push(Call { path: name, line });
                    }
                }
            }
            // `@file:JvmName("Test")` heads a file and states no value: the
            // one-pass reader reads a statement of annotations as layout
            // (`kotlin_annotation_alone` accepts `(`, `)`, `,` and strings but
            // no `=` and no nested call), so filing the call `JvmName` invents
            // one the lexer never has and the `kotlin_file_calls_agree` gate
            // fails. The walk visits the nested `annotation_item` on its own,
            // so it is consumed here and the arm below skips it.
            // Only the bare literal form: `@file:WasmCoroutineMode(isStack
            // SwitchingMode = true)` and `@file:DependsOn("…", options =
            // arrayOf(…))` carry an `=` or a nested call, fall through the
            // matcher, and the lexer DOES file a call for them — silencing
            // those cost four corpus files (kotlin 480 -> 484).
            "file_annotation" if self.kinds.family == Family::Plain => {
                let text = self.text(id);
                let nested_call = {
                    let mut pending = self.children(id);
                    let mut found = false;
                    while let Some(child) = pending.pop() {
                        if self.kind(child) == "call_expression" {
                            found = true;
                            break;
                        }
                        pending.extend(self.children(child));
                    }
                    found
                };
                if !nested_call && !text.contains(&b'=') {
                    let items: Vec<u32> = self
                        .children(id)
                        .into_iter()
                        .filter(|&child| matches!(self.kind(child), "annotation_item" | "annotation"))
                        .collect();
                    self.consumed.extend(items);
                }
            }
            "annotation" | "annotation_item" if self.kinds.family == Family::Plain => {
                if self.consumed.contains(&id) {
                    return;
                }
                // `@kotlin.jvm.JvmName("x")`: a qualified annotation is a run of
                // identifier children, and the first one alone is `kotlin`. The
                // lexer records the whole path as the call, so every qualified
                // annotation in the corpus lost its call (`call
                // kotlin.jvm.JvmName`, 18 rows of the kotlin dump).
                let mut parts: Vec<String> = Vec::new();
                for child in self.children(id) {
                    if self.is_layout(child) {
                        continue;
                    }
                    match self.kind(child) {
                        "identifier" | "simple_identifier" => parts.push(self.text_string(child)),
                        // `@get:Option(…)`, `@file:JvmName(…)`: the use-site
                        // target is a keyword leaf in front of the name, not
                        // part of it. Breaking on it wrote no call at all, so
                        // every `@get:`-targeted annotation lost the call the
                        // lexer files (20 files of the kotlin corpus).
                        "get" | "set" | "field" | "param" | "property" | "receiver" | "file" | "delegate" if parts.is_empty() => {}
                        "annotation_arguments" => break,
                        // `@kotlin.internal.RequireKotlin(…)`: the segment
                        // `internal` is also a Kotlin modifier, so it arrives
                        // as a keyword leaf of its own instead of an
                        // identifier. Breaking there wrote the call `kotlin`
                        // and lost the path the lexer files.
                        _ if self.children(child).is_empty() => parts.push(self.text_string(child)),
                        _ => break,
                    }
                }
                if !parts.is_empty() {
                    let name = parts.join(".");
                    // The event names the call the way the lexer writes any
                    // dotted call: the receiver in the path slot and the last
                    // segment as the callee — `@kotlin.jvm.JvmName("y")` is
                    // `c(n:kotlin.jvm;[0])`, not a call with an empty receiver.
                    let receiver = if parts.len() > 1 {
                        let mut text = "[\"n\",".to_string();
                        push_string(&mut text, &parts[..parts.len() - 1].join("."));
                        text.push(']');
                        text
                    } else {
                        "0".to_string()
                    };
                    let line = self.line(id);
                    let index = self.push_call(name.clone(), line);
                    // The lexer files the annotation's own arguments as an
                    // event holding the call's form, as it does for any other
                    // call written as a statement.
                    if let Some(list) = self.children(id).into_iter().find(|&child| self.kind(child) == "annotation_arguments") {
                        let args = self.arguments(list);
                        self.event(&format!("[\"x\",{line},[\"c\",{index},{receiver},{args}]]"));
                    } else if self.language.name == "scala" {
                        // `@tailrec`, `@InternalApi`, `@inline`: a bare Scala
                        // annotation states just its name. The lexer files an
                        // `x` event for it, and writing only the call above
                        // left every such line with no value the guard could
                        // pair (`n:tailrec` against no event).
                        let mut value = "[\"n\",".to_string();
                        push_string(&mut value, &name);
                        value.push(']');
                        self.event(&format!("[\"x\",{line},{value}]"));
                    }
                }
            }
            // `public string Key { get; set; }`: the lexer reads each accessor
            // as an expression statement and names it `get` / `set`. Nothing
            // read `accessor_declaration`, so a property lost one event per
            // accessor — the largest single C# cluster left.
            // `get;` / `set;`: the notifier token is the value — a keyword leaf
            // carries no expression child, so the arm writes the name itself.
            "accessor_declaration" => {
                if self.language.name == "csharp" && self.cs_arrow_body(id, self.line(id)) {
                    return;
                }
                let name = self
                    .children(id)
                    .into_iter()
                    .map(|child| self.kind(child).to_string())
                    .find(|kind| matches!(kind.as_str(), "get" | "set" | "init" | "add" | "remove"))
                    .or_else(|| {
                        self.children(id)
                            .first()
                            .map(|&child| self.kind(child).to_string())
                    })
                    .unwrap_or_default();
                if !name.is_empty() {
                    let line = self.line(id);
                    // `get; private set;`: the accessor's own modifier words
                    // are the first elements of the value, the keyword last.
                    let mut parts: Vec<String> = Vec::new();
                    for child in self.children(id) {
                        if self.kind(child) == name {
                            break;
                        }
                        for word in self.c_words_of(child) {
                            let mut form = String::from("[\"n\",");
                            push_string(&mut form, &word);
                            form.push(']');
                            parts.push(form);
                        }
                    }
                    let mut keyword = String::from("[\"n\",");
                    push_string(&mut keyword, &name);
                    keyword.push(']');
                    parts.push(keyword);
                    let value = if parts.len() == 1 {
                        parts.pop().unwrap()
                    } else {
                        format!("[\"m\",[{}]]", parts.join(","))
                    };
                    self.lexer_event(b'x', line, &[], &value, false);
                }
                // `get => GetItem(index);`: an expression-bodied accessor's
                // body is an expression statement to the lexer, and its calls
                // were never read (C# corpus: 20 files).
                if self.facts.tag == "CS" {
                    if let Some(body) = self.cs_expression_body(id) {
                        self.form(body);
                    }
                }
            }
            // `public string Key { get; set; }`: the header is a statement to
            // the lexer, and the accessors are its own statements.
            "property_declaration" => self.java_header_event(id),
            // `enum E { A = 1, B }`: every member is an assignment statement to
            // the lexer, and the tree wrote nothing for it, so an enum's own
            // lines were the first loss on most enum-bearing files.
            // `enum E { Binary = 0x00, Number = 1, … }`: the lexer unpacks the
            // member list exactly as it unpacks a declarator list - one
            // assignment to the first member whose value is a tuple of the
            // rest (`t:[0,n:Number,m:[n:Text,0]]`) - so one assignment per
            // member disagreed on every enum in the corpus.
            "enum_body" => {
                let members: Vec<u32> = self
                    .children(id)
                    .into_iter()
                    .filter(|&child| self.kind(child) == "enum_member")
                    .collect();
                self.consumed.extend(members.iter().copied());
                if let Some((first, rest)) = members.split_first() {
                    let line = self.line(*first);
                    let name = self.first_identifier(*first);
                    if let Some(name) = name {
                        let first_value = self.enum_member_value(*first);
                        let parts: Vec<String> = if rest.is_empty() {
                            vec![first_value]
                        } else {
                            let mut parts = vec![first_value];
                            for member in rest {
                                let attr_forms: Vec<String> = if self.language.name == "csharp" {
                                    let mut forms = Vec::new();
                                    let mut attributed = false;
                                    self.csharp_attributes(*member, &mut attributed, &mut forms);
                                    forms
                                } else {
                                    Vec::new()
                                };
                                let member_name = if self.language.name == "csharp" {
                                    self.children(*member)
                                        .into_iter()
                                        .find(|&c| self.kind(c) == "identifier")
                                        .map(|c| self.text_string(c))
                                        .or_else(|| self.first_identifier(*member))
                                } else {
                                    self.first_identifier(*member)
                                };
                                match (member_name, self.enum_member_value(*member)) {
                                    (Some(member_name), value) if value == "0" => {
                                        let mut form = String::from("[\"n\",");
                                        push_string(&mut form, &member_name);
                                        form.push(']');
                                        if attr_forms.is_empty() {
                                            parts.push(form);
                                        } else {
                                            let mut items = attr_forms;
                                            items.push(form);
                                            parts.push(format!("[\"m\",[{}]]", items.join(",")));
                                        }
                                    }
                                    (Some(member_name), value) => {
                                        let mut key = String::from("[\"n\",");
                                        push_string(&mut key, &member_name);
                                        key.push(']');
                                        let mut items = attr_forms;
                                        items.push(key);
                                        items.push(value);
                                        parts.push(format!("[\"m\",[{}]]", items.join(",")));
                                    }
                                    _ => {}
                                }
                            }
                            parts
                        };
                        let value = if parts.len() == 1 {
                            parts[0].clone()
                        } else {
                            format!("[\"t\",[{}]]", parts.join(","))
                        };
                        self.lexer_event(b'a', line, &[name], &value, false);
                    }
                }
            }
            "enum_member" => {
                if self.consumed.contains(&id) {
                    return;
                }
                let line = self.line(id);
                let name = self.first_identifier(id);
                if let Some(name) = name {
                    let value = self
                        .children(id)
                        .into_iter()
                        .filter(|&child| child != id)
                        .rev()
                        .find(|&child| {
                            !matches!(self.kind(child), "identifier" | "=" | ",")
                                && !self.is_layout(child)
                        })
                        .map(|child| self.decl_value(child))
                        .unwrap_or_else(|| "0".to_string());
                    let value = if value.is_empty() { "0".to_string() } else { value };
                    let targets = vec![name];
                    self.lexer_event(b'a', line, &targets, &value, false);
                }
            }
            // `return (byte[])_obj.GetValue(value, n);`, `(DataTable)conv.
            // ReadJson(...)`: the call sits inside a cast, and nothing
            // descended into that node - every cast-and-call in the C# corpus
            // lost its call.
            "cast_expression" => {
                let mut calls = Vec::new();
                for child in self.children(id) {
                    self.c_calls_in_pub(child, &mut calls);
                }
                for call in calls {
                    self.form(call);
                }
            }
            // `Assert.Throws(null, () => G(1))` and `Export(def, () => part.Get())`:
            // a lambda passed as an argument is the whole content of that
            // argument, and the expression reader gives a lambda no form, so
            // every call written inside one stayed in the tree and out of the
            // call table. They are calls all the same — the cast arm below has
            // the same shape of gap — so they are read here, and only the call
            // table is written: a lambda has no value of its own to compare.
            "lambda_expression" if self.language.name == "csharp" => self.cs_lambda_expression(id),
            // `new CVariation(t) { Attribute = new Variation("x") { Pri = 0 } }`:
            // a creation inside an object initialiser is a call of its own, and
            // the initialiser was read for its assignments alone, so every nested
            // creation stayed in the tree and out of the call table.
            // `yield return v;` hands `v` out of the body exactly as `return v;`
            // does, so it is read by the return handler. It used to fall into the
            // arm below, which forms only lambdas, so the yielded expression and
            // every call in it (and every `new T[]` event) vanished from the
            // CST: an iterator accessor such as `get { yield return f(); }` lost
            // its whole body.
            "yield_statement" if self.language.name == "csharp" => self.cs_yield_statement(id),
            "object_initializer" | "array_initializer" | "anonymous_body"
            | "using_statement"
            | "fixed_statement"
                if self.language.name == "csharp" =>
            {
                if matches!(kind, "object_initializer" | "array_initializer" | "anonymous_body") {
                    self.cs_initializer_vars(id);
                }
                if kind == "object_initializer" {
                    self.cs_initializer_first_member(id);
                }
                // `using (a.B()) stmt`: the C# grammar expects a declaration
                // inside `using (...)`, so an expression resource puts `(` into
                // an `ERROR` node and leaves `a.B` outside it as a type/name.
                // Recover calls from the flattened header tokens when errored.
                if kind == "using_statement" && self.cs_has_error(id) {
                    let mut leaves = Vec::new();
                    for child in self.children(id) {
                        if self.kind(child) != "using" {
                            self.cs_collect_leaves(child, &mut leaves);
                        }
                    }
                    if let Some(open) = leaves.iter().position(|&n| self.kind(n) == "(") {
                        let mut depth = 0i32;
                        let mut close = leaves.len();
                        for (i, &n) in leaves[open..].iter().enumerate() {
                            match self.kind(n) {
                                "(" => depth += 1,
                                ")" => {
                                    depth -= 1;
                                    if depth == 0 {
                                        close = open + i;
                                        break;
                                    }
                                }
                                _ => {}
                            }
                        }
                        if close > open + 1 {
                            self.cs_recovered_calls_tokens(&leaves[open + 1..close]);
                        }
                    }
                }
                let mut calls = Vec::new();
                self.lambda_calls(id, &mut calls);
                for call in calls {
                    self.form(call);
                }
            }
            "ERROR" if self.language.name == "csharp" => self.cs_error(id),
            "ERROR" if self.facts.tag == "ERL" => {
                let _ = self.erl_recovered_calls(id);
                self.erl_recovered_events(id);
            }
            "ERROR" if self.facts.tag == "NIM" => {
                let _ = self.nim_recovered_calls(id);
                self.nim_recovered_imports(id);
                self.nim_recovered_events(id);
            }
            "expression_statement" if self.facts.tag == "LUA" => {
                let children = self.children(id);
                if let Some(atail) = children.iter().copied().find(|&c| self.kind(c) == "assignment_tail") {
                    let line = self.line(id);
                    let targets: Vec<String> = children
                        .iter()
                        .copied()
                        .take_while(|&c| c != atail)
                        .filter(|&c| !self.is_layout(c) && self.kind(c) != ",")
                        .map(|n| {
                            let p = self.path_of(n);
                            if p.is_empty() { self.text_string(n) } else { p }
                        })
                        .filter(|s| !s.is_empty())
                        .collect();
                    if !targets.is_empty() {
                        let tname = targets[0].clone();
                        let raw_tail = self.text_string(atail);
                        if let Some((_, rhs)) = raw_tail.split_once('=') {
                            let rhs_t = rhs.trim();
                            if rhs_t.starts_with("require") {
                                let bytes = rhs_t.as_bytes();
                                let mut i = 0;
                                while i < bytes.len() {
                                    if bytes[i] == b'"' || bytes[i] == b'\'' {
                                        let q = bytes[i];
                                        i += 1;
                                        let mut val = String::new();
                                        while i < bytes.len() && bytes[i] != q {
                                            if bytes[i] == b'\\' && i + 1 < bytes.len() {
                                                i += 1;
                                            }
                                            val.push(bytes[i] as char);
                                            i += 1;
                                        }
                                        let alias = tname.rsplit(|c| c == '.' || c == ':').next().unwrap_or("").to_string();
                                        if !val.is_empty() && !alias.is_empty() {
                                            self.facts.imports.push(Import {
                                                line,
                                                module: val,
                                                alias,
                                                kind: IMPORT_MODULE,
                                                ..Import::default()
                                            });
                                        }
                                        break;
                                    }
                                    i += 1;
                                }
                            }
                        }
                        let mut vals: Vec<String> = Vec::new();
                        if let Some(el) = self.children(atail).into_iter().find(|&c| self.kind(c) == "expression_list") {
                            for ec in self.children(el) {
                                let eck = self.kind(ec);
                                if matches!(eck, "nil" | "true" | "false") {
                                    vals.push(format!("[\"n\",\"{eck}\"]"));
                                    continue;
                                }
                                if self.is_layout(ec) || eck == "," {
                                    continue;
                                }
                                if eck == "function_expression" {
                                    let lhs_is_index = children
                                        .iter()
                                        .copied()
                                        .find(|&c| !self.is_layout(c) && c != atail)
                                        .is_some_and(|n| self.kind(n) == "index");
                                    if !lhs_is_index {
                                        let sym = tname.rsplit(|c| c == '.' || c == ':').next().unwrap_or(&tname).to_string();
                                        if !sym.is_empty() {
                                            self.bound.push((ec, sym));
                                        }
                                    }
                                }
                                let f = self.form(ec);
                                vals.push(if f.is_empty() { "0".to_string() } else { f });
                            }
                        }
                        let val = if vals.is_empty() {
                            "0".to_string()
                        } else if vals.len() == 1 {
                            vals.remove(0)
                        } else {
                            format!("[\"t\",[{}]]", vals.join(","))
                        };
                        self.lexer_event(b'a', line, &targets, &val, false);
                    }
                } else {
                    self.expression_statement(id);
                }
            }
            "expression_statement" if self.facts.tag == "GROOVY" => {
                if let Some(assign) = self.child_of_kind(id, "assignment") {
                    if self.groovy_assignment(assign) {
                        return;
                    }
                }
                self.expression_statement(id);
            }
            "expression_statement" => self.expression_statement(id),
            "command_call" if matches!(self.facts.tag.as_str(), "RB" | "CR" | "NIM") => {
                let val = self.form(id);
                if !val.is_empty() && val != "0" {
                    self.lexer_event(b'x', self.line(id), &[], &val, false);
                }
            }
            // `[a(), b()]`, `[k: a(), j: b()]`: a list or map literal holds
            // every element, but only one call under it was formed, so all
            // but the first were fallbacks.
            "list_literal" | "map_literal" if self.facts.tag == "GROOVY" => {
                let mut stack: Vec<u32> = self.children(id);
                stack.reverse();
                while let Some(child) = stack.pop() {
                    if matches!(self.kind(child), "call" | "constructor_call") {
                        let _ = self.form(child);
                        continue;
                    }
                    let kids = self.children(child);
                    for kid in kids.into_iter().rev() {
                        stack.push(kid);
                    }
                }
            }
            // Groovy's `println x.y()`, `includeBuild(x)`: a command is a call
            // without parentheses, and the one-pass reader records the calls
            // of its arguments (`x.y`), not the command name. Nothing formed
            // them here, so every such call was a fallback.
            "command_statement" if self.facts.tag == "GROOVY" => {
                let mut stack: Vec<u32> = self.children(id);
                stack.reverse();
                while let Some(child) = stack.pop() {
                    match self.kind(child) {
                        "call" => {
                            let _ = self.form(child);
                            continue;
                        }
                        // `CacheBuilder cacheBuilder = Mock()`: the argument is
                        // an assignment the one-pass reader binds as a var.
                        "assignment" => {
                            let _ = self.groovy_assignment(child);
                            continue;
                        }
                        _ => {}
                    }
                    let kids = self.children(child);
                    for kid in kids.into_iter().rev() {
                        stack.push(kid);
                    }
                }
            }
            "when_statement" | "elif_clause" | "of_clause" if self.facts.tag == "NIM" => {
                for ch in self.children(id) {
                    let ck = self.kind(ch);
                    if matches!(ck, ":" | "suite" | "inline_suite" | "block_suite" | "elif_clause" | "else_clause") {
                        break;
                    }
                    if matches!(ck, "when" | "elif" | "of" | ",") || self.is_layout(ch) {
                        continue;
                    }
                    let _ = self.form(ch);
                }
            }
            "discard_statement" | "yield_statement" | "inline_body" if self.facts.tag == "NIM" => {
                for ch in self.children(id) {
                    let ck = self.kind(ch);
                    if matches!(ck, "discard" | "yield") || self.is_layout(ch) {
                        continue;
                    }
                    let _ = self.form(ch);
                }
            }
            "inline_statement" if self.facts.tag == "NIM" => {
                if let Some(ch) = self.expression_child(id) {
                    if self.kind(ch) != "command_call" {
                        self.statement_node(id, ch);
                    }
                }
            }
            "if_statement" | "unless_statement" | "elsif_clause" | "case_statement" | "when_clause" | "while_statement" | "until_statement"
                if self.facts.tag == "RB" =>
            {
                let line = self.line(id);
                let mut parts = Vec::new();
                for ch in self.children(id) {
                    let ck = self.kind(ch);
                    if matches!(ck, "body" | "else_clause" | "elsif_clause" | "when_clause" | "then_token" | "end") {
                        break;
                    }
                    if matches!(ck, "if" | "unless" | "elsif" | "case" | "when" | "while" | "until") {
                        continue;
                    }
                    if self.is_layout(ch) {
                        continue;
                    }
                    let f = self.form(ch);
                    if !f.is_empty() && f != "0" {
                        parts.push(f);
                    }
                }
                if parts.len() == 1 {
                    self.lexer_event(b'x', line, &[], &parts[0], false);
                } else if parts.len() > 1 {
                    self.lexer_event(b'x', line, &[], &format!("[\"m\",[{}]]", parts.join(",")), false);
                }
            }
            "multiple_assignment" if self.facts.tag == "RB" => {
                let children = self.children(id);
                let line = self.line(id);
                if let Some(eq) = children.iter().position(|&c| self.kind(c) == "=") {
                    let mut targets = Vec::new();
                    for &c in &children[..eq] {
                        if self.is_layout(c) || self.kind(c) == "," {
                            continue;
                        }
                        let p = self.path_of(c);
                        if !p.is_empty() {
                            targets.push(p);
                        }
                    }
                    let mut vals = Vec::new();
                    for &c in &children[eq + 1..] {
                        if self.is_layout(c) || self.kind(c) == "," {
                            continue;
                        }
                        let f = self.form(c);
                        vals.push(if f.is_empty() { "0".to_string() } else { f });
                    }
                    if !targets.is_empty() && !vals.is_empty() {
                        let val = if vals.len() == 1 {
                            vals.remove(0)
                        } else {
                            format!("[\"t\",[{}]]", vals.join(","))
                        };
                        self.lexer_event(b'a', line, &targets, &val, false);
                    }
                }
            }
            "import_statement" | "include_statement" | "from_statement" if self.facts.tag == "NIM" => {
                self.nim_import(id);
            }
            "value_declaration" if self.facts.tag == "NIM" => {
                let children = self.children(id);
                let eq = children.iter().position(|&c| self.kind(c) == "=");
                let colon = children.iter().position(|&c| self.kind(c) == ":");
                let end_names = colon.or(eq).unwrap_or(children.len());
                let mut targets = Vec::new();
                for &c in &children[..end_names] {
                    if self.kind(c) == "identifier" {
                        let name = self.text_string(c);
                        if !name.is_empty() {
                            targets.push(name);
                        }
                    }
                }
                if let Some(col) = colon {
                    let stop = eq.unwrap_or(children.len());
                    if let Some(ty) = children[col + 1..stop].iter().copied().find_map(|c| self.leaf_name(c)) {
                        if ty.chars().next().is_some_and(|ch| ch.is_ascii_uppercase()) {
                            for t in &targets {
                                self.facts.vars.push((t.clone(), ty.clone()));
                            }
                        }
                    }
                }
                if let Some(eq_idx) = eq {
                    let line = self.line(id);
                    if let Some(&rhs) = children[eq_idx + 1..].iter().find(|&&c| !self.is_layout(c)) {
                        if self.kind(rhs) == "call" {
                            if let Some(callee) = self.children(rhs).first().copied().and_then(|c| self.leaf_name(c)) {
                                if callee.chars().next().is_some_and(|ch| ch.is_ascii_uppercase()) {
                                    for t in &targets {
                                        self.facts.vars.push((t.clone(), callee.clone()));
                                    }
                                }
                            }
                        }
                        let val = self.form(rhs);
                        if !targets.is_empty() {
                            self.lexer_event(b'a', line, &targets, &val, false);
                        }
                    }
                }
            }
            "include_statement" if matches!(self.facts.tag.as_str(), "RB" | "CR") => {
                let line = self.line(id);
                let children = self.children(id);
                let kw = children
                    .first()
                    .map(|&c| self.text_string(c))
                    .filter(|k| matches!(k.as_str(), "include" | "extend" | "prepend"))
                    .unwrap_or_else(|| "include".to_string());
                let idx = self.push_call(kw, line);
                let mut args = Vec::new();
                for &c in children.iter().skip(1) {
                    if !self.is_layout(c) {
                        let v = self.form(c);
                        if !v.is_empty() {
                            args.push(v);
                        }
                    }
                }
                let val = format!("[\"c\",{idx},0,[{}]]", args.join(","));
                self.lexer_event(b'x', line, &[], &val, false);
            }
            // `for my $x (@list)` reads like `foreach` in the one-pass reader;
            // `for (;;)` is classic_for and keeps its own arm.
            "foreach_statement" | "for_statement"
                if self.facts.tag == "PL" && self.child_of_kind(id, "classic_for").is_none() =>
            {
                self.perl_loop_header(id);
            }
            "return_statement" if self.facts.tag == "PL" => {
                let line = self.line(id);
                let val = self
                    .children(id)
                    .into_iter()
                    .find(|&c| !self.is_layout(c) && !matches!(self.kind(c), "return" | ";"))
                    .map(|c| self.form(c))
                    .filter(|v| !v.is_empty())
                    .unwrap_or_else(|| "0".to_string());
                self.lexer_event(b'r', line, &[], &val, false);
            }
            "my_declaration" if self.facts.tag == "PL" => {
                let line = self.line(id);
                let children = self.children(id);
                if let Some(eq_pos) = children.iter().position(|&c| self.kind(c) == "=") {
                    let mut targets = Vec::new();
                    for &c in &children[..eq_pos] {
                        if self.kind(c) == "variable" {
                            let t = self.text_string(c).trim_start_matches(|ch| matches!(ch, '$' | '@' | '%' | '#')).replace("::", ".");
                            if !t.is_empty() { targets.push(t); }
                        } else if self.kind(c) == "variable_declarator" {
                            for sub in self.children(c) {
                                if self.kind(sub) == "variable" {
                                    let t = self.text_string(sub).trim_start_matches(|ch| matches!(ch, '$' | '@' | '%' | '#')).replace("::", ".");
                                    if !t.is_empty() { targets.push(t); }
                                } else if self.kind(sub) == "paren_variables" {
                                    for pv in self.children(sub) {
                                        if self.kind(pv) == "variable" {
                                            let t = self.text_string(pv).trim_start_matches(|ch| matches!(ch, '$' | '@' | '%' | '#')).replace("::", ".");
                                            if !t.is_empty() { targets.push(t); }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    let rhs = children[eq_pos + 1..].iter().copied().find(|&c| !self.is_layout(c) && self.kind(c) != ";");
                    if !targets.is_empty() {
                        let val = rhs.map(|r| self.form(r)).filter(|v| !v.is_empty()).unwrap_or_else(|| "0".to_string());
                        self.lexer_event(b'a', line, &targets, &val, false);
                    }
                }
            }
            "print_statement" | "list_statement" if self.facts.tag == "PL" => {
                let line = self.line(id);
                if let Some(first) = self.children(id).into_iter().find(|&c| !self.is_layout(c)) {
                    let kw = self.text_string(first);
                    if !kw.is_empty() {
                        let idx = self.push_call(kw, line);
                        let mut args = Vec::new();
                        for c in self.children(id).into_iter().skip(1) {
                            if !self.is_layout(c) && !matches!(self.kind(c), "," | ";") {
                                let v = self.form(c);
                                if !v.is_empty() {
                                    args.push(v);
                                }
                            }
                        }
                        let val = format!("[\"c\",{idx},0,[{}]]", args.join(","));
                        self.lexer_event(b'x', line, &[], &val, false);
                    }
                }
            }
            "package_statement" if self.facts.tag == "PL" => {
                let line = self.line(id);
                let idx = self.push_call("package".to_string(), line);
                let arg = self
                    .child_of_kind(id, "module_name")
                    .map(|mn| {
                        // A module path is source text: written by the JSON
                        // string writer, not spliced between two quotes.
                        let mut atom = String::from("[\"n\",");
                        push_string(&mut atom, &self.text_string(mn).replace("::", "."));
                        atom.push(']');
                        atom
                    })
                    .unwrap_or_default();
                let val = if arg.is_empty() {
                    format!("[\"c\",{idx},0,[]]")
                } else {
                    format!("[\"c\",{idx},0,[{arg}]]")
                };
                self.lexer_event(b'x', line, &[], &val, false);
            }
            "use_statement" if self.facts.tag == "PL" => {
                let line = self.line(id);
                if let Some(mn) = self.child_of_kind(id, "module_name") {
                    let module = self.text_string(mn).replace("::", ".");
                    let alias = module.rsplit('.').next().unwrap_or(&module).to_string();
                    if !module.is_empty() {
                        self.facts.imports.push(Import {
                            line,
                            module,
                            name: String::new(),
                            alias,
                            ..Import::default()
                        });
                    }
                } else if let Some(st) = self.child_of_kind(id, "string") {
                    let raw = self.text_string(st);
                    let module = raw.trim_matches(|c| c == '"' || c == '\'').to_string();
                    if !module.is_empty() {
                        self.facts.imports.push(Import {
                            line,
                            module: module.clone(),
                            name: String::new(),
                            alias: module,
                            ..Import::default()
                        });
                    }
                }
            }
            "import_declaration" if self.facts.tag == "GROOVY" => {
                let line = self.line(id);
                if let Some(dn) = self.child_of_kind(id, "dotted_name") {
                    let module = self.text_string(dn);
                    let children = self.children(id);
                    let star = children.iter().any(|&c| self.kind(c) == "*");
                    let alias = if star {
                        String::new()
                    } else if let Some(as_pos) = children.iter().position(|&c| self.kind(c) == "as") {
                        children[as_pos + 1..]
                            .iter()
                            .copied()
                            .find(|&c| self.kind(c) == "identifier")
                            .map(|c| self.text_string(c))
                            .unwrap_or_default()
                    } else {
                        module.rsplit('.').next().unwrap_or(&module).to_string()
                    };
                    if !module.is_empty() {
                        self.facts.imports.push(Import {
                            line,
                            module,
                            name: String::new(),
                            alias,
                            kind: if star { IMPORT_STAR } else { Import::default().kind },
                            ..Import::default()
                        });
                    }
                }
            }
            "field_or_method" if self.facts.tag == "GROOVY" && self.child_of_kind(id, "initializer").is_some() => {
                let line = self.line(id);
                let children = self.children(id);
                if let Some(init_pos) = children.iter().position(|&c| self.kind(c) == "initializer") {
                    let target = children[..init_pos]
                        .iter()
                        .rev()
                        .copied()
                        .find(|&c| self.kind(c) == "identifier")
                        .map(|c| self.text_string(c));
                    let init = children[init_pos];
                    if let (Some(target), Some(rhs)) = (
                        target,
                        self.children(init).into_iter().find(|&c| !self.is_layout(c) && self.kind(c) != "="),
                    ) {
                        let ctor = if self.kind(rhs) == "constructor_call" {
                            Some(rhs)
                        } else if self.kind(rhs) == "call" {
                            self.children(rhs).first().copied().filter(|&c| self.kind(c) == "constructor_call")
                        } else {
                            None
                        };
                        if let Some(ctor) = ctor {
                            if let Some(t) = self.children(ctor).into_iter().find(|&c| !self.is_layout(c) && self.kind(c) != "new") {
                                let cname = if self.kind(t) == "call" {
                                    self.children(t).first().copied().and_then(|c| self.leaf_name(c))
                                } else {
                                    self.leaf_name(t)
                                };
                                if let Some(cname) = cname {
                                    self.facts.vars.push((target.clone(), cname));
                                }
                            }
                        }
                        let val = self.form(rhs);
                        self.lexer_event(b'a', line, &[target], &val, false);
                    }
                }
            }
            "annotation" if self.facts.tag == "GROOVY" => {
                let line = self.line(id);
                let names: Vec<String> = self
                    .children(id)
                    .into_iter()
                    .filter(|&c| self.kind(c) == "identifier")
                    .map(|c| self.text_string(c))
                    .collect();
                if !names.is_empty() {
                    let full = names.join(".");
                    if let Some(arg_list) = self.child_of_kind(id, "argument_list") {
                        let idx = self.push_call(full, line);
                        let args = self.arguments(arg_list);
                        self.lexer_event(b'x', line, &[], &format!("[\"c\",{idx},0,{args}]"), false);
                    } else {
                        let mut val = String::from("[\"n\",");
                        push_string(&mut val, &full);
                        val.push(']');
                        self.lexer_event(b'x', line, &[], &val, false);
                    }
                }
            }
            "package_declaration" if self.facts.tag == "GROOVY" => {
                let line = self.line(id);
                if let Some(dn) = self.child_of_kind(id, "dotted_name") {
                    let path = self.text_string(dn);
                    let mut val = String::from("[\"m\",[[\"n\",\"package\"],[\"n\",");
                    push_string(&mut val, &path);
                    val.push_str("]]]");
                    self.lexer_event(b'x', line, &[], &val, false);
                }
            }
            "pragma_directive" if self.facts.tag == "SOL" => {
                let raw = self.text_string(id);
                if raw.contains('=') {
                    let line = self.line(id);
                    self.lexer_event(b'a', line, &["solidity".to_string()], "0", false);
                } else {
                    self.decl_statement(id);
                }
            }
            "alias_declaration" if self.facts.tag == "CR" => {
                let children = self.children(id);
                if let Some(eq) = children.iter().position(|&c| self.kind(c) == "=") {
                    if let Some(name) = children[..eq].iter().rev().find_map(|&c| self.leaf_name(c)) {
                        let rhs = children[eq + 1..].iter().copied().find(|&c| !self.is_layout(c));
                        let val = rhs.map(|c| {
                            let f = self.form(c);
                            if !f.is_empty() && f != "0" {
                                f
                            } else {
                                let t = self.text_string(c).trim().replace("::", ".");
                                if t.is_empty() {
                                    "0".to_string()
                                } else {
                                    let mut o = String::from("[\"n\",");
                                    push_string(&mut o, &t);
                                    o.push(']');
                                    o
                                }
                            }
                        }).unwrap_or_else(|| "0".to_string());
                        let val = if self.text_string(id).trim().ends_with('*') && val != "0" {
                            let mut m = String::from("[\"m\",["); m.push_str(&val); m.push_str(",[\"n\",\"end\"]]]"); m
                        } else {
                            val
                        };
                        self.lexer_event(b'a', self.line(id), &[name], &val, false);
                    }
                }
            }
            "var_declaration" if self.facts.tag == "ZIG" => {
                let children = self.children(id);
                if let Some(eq) = children.iter().position(|&c| self.kind(c) == "=") {
                    if let Some(name) = children[..eq].iter().rev().find_map(|&c| self.leaf_name(c)) {
                        let rhs = children[eq + 1..].iter().copied().find(|&c| !self.is_layout(c));
                        let val = rhs.map(|c| self.form(c)).filter(|v| !v.is_empty()).unwrap_or_else(|| "0".to_string());
                        self.lexer_event(b'a', self.line(id), &[name], &val, false);
                    }
                }
            }
            "begin_block" if self.facts.tag == "AWK" => {
                self.lexer_event(b'x', self.line(id), &[], "[\"n\",\"BEGIN\"]", false);
            }
            "end_block" if self.facts.tag == "AWK" => {
                self.lexer_event(b'x', self.line(id), &[], "[\"n\",\"END\"]", false);
            }
            "print_statement" | "delete_statement" if self.facts.tag == "AWK" => {
                self.decl_statement(id);
            }
            "pattern_rule" if self.facts.tag == "AWK" => {
                if let Some(first) = self.children(id).into_iter().find(|&c| !self.is_layout(c) && self.kind(c) != "block") {
                    let val = self.form(first);
                    if !val.is_empty() && val != "0" {
                        self.lexer_event(b'x', self.line(first), &[], &val, false);
                    }
                }
            }
            "unit_header" | "program_header" if self.facts.tag == "PAS" => {
                let line = self.line(id);
                let kw = if kind == "unit_header" { "unit" } else { "program" };
                let name = self
                    .children(id)
                    .into_iter()
                    .find(|&c| matches!(self.kind(c), "dotted_name" | "identifier"))
                    .map(|c| self.text_string(c).to_ascii_lowercase())
                    .unwrap_or_default();
                let val = if name.is_empty() {
                    format!("[\"n\",\"{kw}\"]")
                } else {
                    let mut n = String::from("[\"n\",");
                    push_string(&mut n, &name);
                    n.push(']');
                    format!("[\"m\",[[\"n\",\"{kw}\"],{n}]]")
                };
                self.lexer_event(b'x', line, &[], &val, false);
            }
            "const_declaration" | "type_declaration" if self.facts.tag == "PAS" => {
                let children = self.children(id);
                let line = self.line(id);
                if let Some(eq) = children.iter().position(|&c| self.kind(c) == "=") {
                    if let Some(name) = children[..eq]
                        .iter()
                        .copied()
                        .find(|&c| !self.is_layout(c))
                        .map(|c| self.text_string(c).to_ascii_lowercase())
                        .filter(|n| !n.is_empty())
                    {
                        let mut parts = Vec::new();
                        for &c in &children[eq + 1..] {
                            let ck = self.kind(c);
                            if ck == "record" {
                                parts.push("[\"n\",\"record\"]".to_string());
                                continue;
                            }
                            if ck == "field_list" {
                                for fc in self.children(c) {
                                    let fck = self.kind(fc);
                                    if fck == ";" { break; }
                                    if self.is_layout(fc) || matches!(fck, ":" | ",") { continue; }
                                    if fck == "identifier_list" {
                                        for ic in self.children(fc) {
                                            if self.kind(ic) == "identifier" {
                                                let nm = self.text_string(ic).to_ascii_lowercase();
                                                let mut n = String::from("[\"n\",");
                                                push_string(&mut n, &nm);
                                                n.push(']');
                                                parts.push(n);
                                            }
                                        }
                                    } else {
                                        let f = self.form(fc);
                                        if !f.is_empty() && f != "0" {
                                            parts.push(f);
                                        }
                                    }
                                }
                                continue;
                            }
                            if matches!(ck, "nil" | "true" | "false") {
                                parts.push(format!("[\"n\",\"{ck}\"]"));
                            } else if !self.is_layout(c) && ck != ";" {
                                let f = self.form(c);
                                if !f.is_empty() && f != "0" {
                                    parts.push(f);
                                }
                            }
                        }
                        let val = if parts.is_empty() {
                            "0".to_string()
                        } else if parts.len() == 1 {
                            parts.into_iter().next().unwrap()
                        } else {
                            format!("[\"m\",[{}]]", parts.join(","))
                        };
                        self.lexer_event(b'a', line, &[name], &val, false);
                        return;
                    }
                }
                self.decl_statement(id);
            }
            "if_statement" | "while_statement" | "repeat_statement" | "case_statement" | "with_statement" if self.facts.tag == "PAS" => {
                let children = self.children(id);
                if kind == "repeat_statement" {
                    if let Some(until_pos) = children.iter().position(|&c| self.kind(c) == "until") {
                        if let Some(&cond) = children[until_pos + 1..].iter().find(|&&c| !self.is_layout(c)) {
                            let val = self.form(cond);
                            if !val.is_empty() && val != "0" {
                                self.lexer_event(b'x', self.line(cond), &[], &val, false);
                            }
                        }
                    }
                } else {
                    for c in children {
                        let ck = self.kind(c);
                        if self.is_layout(c) || matches!(ck, "if" | "while" | "case" | "with") {
                            continue;
                        }
                        if matches!(ck, "then" | "do" | "of") {
                            break;
                        }
                        let cond_val = self.form(c);
                        if !cond_val.is_empty() && cond_val != "0" {
                            let mut items = Vec::new();
                            if kind == "while_statement" {
                                items.push("[\"n\",\"while\"]".to_string());
                            }
                            items.push(cond_val);
                            if kind == "if_statement" || kind == "while_statement" {
                                let ch_all = self.children(id);
                                let kw_sep = if kind == "if_statement" { "then" } else { "do" };
                                if let Some(sp) = ch_all.iter().position(|&x| self.kind(x) == kw_sep) {
                                    if let Some(&br) = ch_all[sp + 1..].iter().find(|&&x| !self.is_layout(x)) {
                                        let is_blk = self.kind(br) == "block";
                                        let first_st = if is_blk {
                                            self.children(br).into_iter().find(|&x| {
                                                let xk = self.kind(x);
                                                !self.is_layout(x) && !matches!(xk, "begin" | "end" | ";")
                                            })
                                        } else {
                                            Some(br)
                                        };
                                        if let Some(st) = first_st {
                                            let is_assign = self.kind(st) == "assignment"
                                                || (self.kind(st) == "expression_statement"
                                                    && self.children(st).into_iter().any(|x| self.kind(x) == "assignment"));
                                            if !is_assign {
                                                let sf = self.form(st);
                                                if !sf.is_empty() && sf != "0" {
                                                    if is_blk {
                                                        items.push("[\"n\",\"begin\"]".to_string());
                                                    }
                                                    items.push(sf);
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                            let val = if items.len() == 1 {
                                items.into_iter().next().unwrap()
                            } else {
                                format!("[\"m\",[{}]]", items.join(","))
                            };
                            self.lexer_event(b'x', self.line(id), &[], &val, false);
                        }
                        break;
                    }
                    if kind == "if_statement" {
                        let ch2 = self.children(id);
                        let mut anchors: Vec<(u32, u32)> = Vec::new();
                        if let Some(tp) = ch2.iter().position(|&c| self.kind(c) == "then") {
                            if let Some(&br) = ch2[tp + 1..].iter().find(|&&c| !self.is_layout(c)) {
                                anchors.push((self.line(id), br));
                            }
                        }
                        if let Some(ep) = ch2.iter().position(|&c| self.kind(c) == "else") {
                            if let Some(&br) = ch2[ep + 1..].iter().find(|&&c| !self.is_layout(c)) {
                                anchors.push((self.line(ch2[ep]), br));
                            }
                        }
                        for (aline, br) in anchors {
                            let first_stmt = if self.kind(br) == "block" {
                                self.children(br).into_iter().find(|&c| {
                                    let ck = self.kind(c);
                                    !self.is_layout(c) && !matches!(ck, "begin" | "end" | ";")
                                })
                            } else {
                                Some(br)
                            };
                            if let Some(st) = first_stmt {
                                let assign_opt = if self.kind(st) == "expression_statement" {
                                    self.children(st).into_iter().find(|&c| self.kind(c) == "assignment")
                                } else if self.kind(st) == "assignment" {
                                    Some(st)
                                } else {
                                    None
                                };
                                if let Some(asg) = assign_opt {
                                    let is_then_near = aline == self.line(id) && self.line(asg) <= aline + 1;
                                    if self.line(asg) > aline + 1 || is_then_near {
                                        let ach = self.children(asg);
                                        if let Some(ap) = ach.iter().position(|&c| self.kind(c) == ":=") {
                                            if let Some(&lhs) = ach[..ap].iter().find(|&&c| !self.is_layout(c)) {
                                                let tname = self.path_of(lhs).to_ascii_lowercase();
                                                let tname = if tname.is_empty() {
                                                    self.text_string(lhs).to_ascii_lowercase()
                                                } else {
                                                    tname
                                                };
                                                if !tname.is_empty() {
                                                    let val = ach[ap + 1..]
                                                        .iter()
                                                        .copied()
                                                        .find(|&c| !self.is_layout(c))
                                                        .map(|c| {
                                                            let f = self.form(c);
                                                            if f.is_empty() { "0".to_string() } else { f }
                                                        })
                                                        .unwrap_or_else(|| "0".to_string());
                                                    let final_val = if is_then_near {
                                                        let cform = ch2.iter().copied()
                                                            .find(|&x| !self.is_layout(x) && !matches!(self.kind(x), "if" | "then" | "else"))
                                                            .map(|x| self.form(x))
                                                            .unwrap_or_default();
                                                        if !cform.is_empty() && cform != "0" {
                                                            if val == "0" { cform } else { format!("[\"m\",[{}]]", format!("{cform},{val}")) }
                                                        } else {
                                                            val
                                                        }
                                                    } else {
                                                        val
                                                    };
                                                    self.lexer_event(b'a', aline, &[tname], &final_val, false);
                                                }
                                            }
                                        }
                                    }
                                } else if self.kind(br) == "block" && self.line(st) > aline + 1 {
                                    let sf = self.form(st);
                                    if !sf.is_empty() && sf != "0" {
                                        let val = format!("[\"m\",[[\"n\",\"begin\"],{sf}]]");
                                        self.lexer_event(b'x', aline, &[], &val, false);
                                    }
                                }
                            }
                        }
                    }
                }
            }
            "for_statement" if self.facts.tag == "PAS" => {
                let children = self.children(id);
                let line = self.line(id);
                if let Some(assign_pos) = children.iter().position(|&c| self.kind(c) == ":=") {
                    if let Some(name) = children[..assign_pos]
                        .iter()
                        .copied()
                        .find(|&c| self.kind(c) == "identifier")
                        .map(|c| self.text_string(c).to_ascii_lowercase())
                    {
                        let mut parts = Vec::new();
                        for &c in &children[assign_pos + 1..] {
                            let ck = self.kind(c);
                            if ck == "do" { break; }
                            if matches!(ck, "to" | "downto") {
                                parts.push(format!("[\"n\",\"{ck}\"]"));
                                continue;
                            }
                            if self.is_layout(c) { continue; }
                            let f = self.form(c);
                            if !f.is_empty() && f != "0" {
                                parts.push(f);
                            }
                        }
                        let val = if parts.is_empty() {
                            "0".to_string()
                        } else if parts.len() == 1 {
                            parts.into_iter().next().unwrap()
                        } else {
                            format!("[\"m\",[{}]]", parts.join(","))
                        };
                        self.lexer_event(b'a', line, &[name], &val, false);
                    }
                }
            }
            "section_marker" if self.facts.tag == "PAS" => {
                let sec = self.text_string(id).to_ascii_lowercase();
                if sec == "implementation" || sec == "interface" {
                    let mut sib = self.node(id).next_sibling;
                    while sib != NONE && self.is_layout(sib) {
                        sib = self.node(sib).next_sibling;
                    }
                    if sib != NONE {
                        let line = self.line(id);
                        match self.kind(sib) {
                            "uses_clause" => {
                                let units: Vec<String> = self
                                    .children(sib)
                                    .into_iter()
                                    .filter(|&c| self.kind(c) == "dotted_name")
                                    .map(|c| self.text_string(c).to_ascii_lowercase())
                                    .filter(|s| !s.is_empty())
                                    .collect();
                                if !units.is_empty() {
                                    let mut head = format!(r#"["m",[["n","{sec}"],["n","uses"],["n","#);
                                    push_string(&mut head, &units[0]);
                                    head.push_str("]]]");
                                    let val = if units.len() == 1 {
                                        head
                                    } else {
                                        let mut items = vec![head];
                                        for u in &units[1..] {
                                            let mut n = String::from(r#"["n","#);
                                            push_string(&mut n, u);
                                            n.push(']');
                                            items.push(n);
                                        }
                                        format!(r#"["t",[{}]]"#, items.join(","))
                                    };
                                    self.lexer_event(b'x', line, &[], &val, false);
                                }
                            }
                            "unit_end" if sec == "implementation" => {
                                self.lexer_event(b'x', line, &[], "[\"m\",[[\"n\",\"implementation\"],[\"n\",\"end\"]]]", false);
                            }
                            "routine_declaration" if sec == "implementation" => {
                                let rch = self.children(sib);
                                let kw = rch.first().map(|&c| self.text_string(c).to_ascii_lowercase()).unwrap_or_default();
                                let rname = rch.iter().copied().find(|&c| self.kind(c) == "identifier").map(|c| self.text_string(c).to_ascii_lowercase()).unwrap_or_default();
                                if !kw.is_empty() && !rname.is_empty() {
                                    let mut items = vec!["[\"n\",\"implementation\"]".to_string()];
                                    let mut n1 = String::from("[\"n\",");
                                    push_string(&mut n1, &kw);
                                    n1.push(']');
                                    items.push(n1);
                                    let mut n2 = String::from("[\"n\",");
                                    push_string(&mut n2, &rname);
                                    n2.push(']');
                                    items.push(n2);
                                    if let Some(col) = rch.iter().position(|&c| self.kind(c) == ":") {
                                        for &tc in &rch[col + 1..] {
                                            let tck = self.kind(tc);
                                            if tck == ";" { break; }
                                            if !self.is_layout(tc) {
                                                let tf = self.form(tc);
                                                if !tf.is_empty() && tf != "0" {
                                                    items.push(tf);
                                                }
                                            }
                                        }
                                    }
                                    self.lexer_event(b'x', line, &[], &format!("[\"m\",[{}]]", items.join(",")), false);
                                }
                            }
                            _ => {}
                        }
                    }
                }
            }
            "field_list" if self.facts.tag == "PAS" => {
                let children = self.children(id);
                let mut cur_line: Option<u32> = None;
                let mut cur_parts: Vec<String> = Vec::new();
                for c in children {
                    let ck = self.kind(c);
                    if ck == ";" {
                        if let Some(ln) = cur_line.take() {
                            if !cur_parts.is_empty() {
                                let val = if cur_parts.len() == 1 {
                                    cur_parts.remove(0)
                                } else {
                                    format!("[\"m\",[{}]]", cur_parts.join(","))
                                };
                                self.lexer_event(b'x', ln, &[], &val, false);
                                cur_parts.clear();
                            }
                        }
                        continue;
                    }
                    if self.is_layout(c) || matches!(ck, ":" | ",") {
                        continue;
                    }
                    if cur_line.is_none() {
                        cur_line = Some(self.line(c));
                    }
                    if ck == "identifier_list" {
                        for id_c in self.children(c) {
                            if self.kind(id_c) == "identifier" {
                                let nm = self.text_string(id_c).to_ascii_lowercase();
                                let mut n = String::from("[\"n\",");
                                push_string(&mut n, &nm);
                                n.push(']');
                                cur_parts.push(n);
                            }
                        }
                    } else {
                        let f = self.form(c);
                        if !f.is_empty() && f != "0" {
                            cur_parts.push(f);
                        } else if ck == "identifier" {
                            let nm = self.text_string(c).to_ascii_lowercase();
                            let mut n = String::from("[\"n\",");
                            push_string(&mut n, &nm);
                            n.push(']');
                            cur_parts.push(n);
                        }
                    }
                }
                if let Some(ln) = cur_line {
                    if !cur_parts.is_empty() {
                        let val = if cur_parts.len() == 1 {
                            cur_parts.remove(0)
                        } else {
                            format!("[\"m\",[{}]]", cur_parts.join(","))
                        };
                        self.lexer_event(b'x', ln, &[], &val, false);
                    }
                }
            }
            "variable_declaration" if self.facts.tag == "PAS" => {
                let children = self.children(id);
                let line = self.line(id);
                if let Some(eq) = children.iter().position(|&c| self.kind(c) == "=") {
                    let name = children[..eq]
                        .iter()
                        .copied()
                        .find_map(|c| {
                            if self.kind(c) == "identifier_list" {
                                self.children(c).into_iter().find(|&ic| self.kind(ic) == "identifier").map(|ic| self.text_string(ic).to_ascii_lowercase())
                            } else if self.kind(c) == "identifier" {
                                Some(self.text_string(c).to_ascii_lowercase())
                            } else {
                                None
                            }
                        })
                        .unwrap_or_default();
                    if !name.is_empty() {
                        let mut parts = Vec::new();
                        for &c in &children[eq + 1..] {
                            let ck = self.kind(c);
                            if matches!(ck, "nil" | "true" | "false") {
                                parts.push(format!("[\"n\",\"{ck}\"]"));
                            } else if !self.is_layout(c) && ck != ";" {
                                let f = self.form(c);
                                if !f.is_empty() && f != "0" {
                                    parts.push(f);
                                }
                            }
                        }
                        let val = if parts.is_empty() {
                            "0".to_string()
                        } else if parts.len() == 1 {
                            parts.into_iter().next().unwrap()
                        } else {
                            format!("[\"m\",[{}]]", parts.join(","))
                        };
                        self.lexer_event(b'a', line, &[name], &val, false);
                        return;
                    }
                }
                let mut names: Vec<String> = Vec::new();
                let mut tparts: Vec<String> = Vec::new();
                let mut seen_colon = false;
                for c in children {
                    let ck = self.kind(c);
                    if ck == ":" {
                        seen_colon = true;
                        continue;
                    }
                    if self.is_layout(c) || matches!(ck, ";" | ",") {
                        continue;
                    }
                    if !seen_colon {
                        if ck == "identifier_list" {
                            for ic in self.children(c) {
                                if self.kind(ic) == "identifier" {
                                    names.push(self.text_string(ic).to_ascii_lowercase());
                                }
                            }
                        } else if ck == "identifier" {
                            names.push(self.text_string(c).to_ascii_lowercase());
                        }
                    } else {
                        let f = self.form(c);
                        if !f.is_empty() && f != "0" {
                            tparts.push(f);
                        }
                    }
                }
                if !names.is_empty() && !tparts.is_empty() {
                    let last = names.pop().unwrap();
                    let mut last_m = vec![{
                        let mut n = String::from(r#"["n","#);
                        push_string(&mut n, &last);
                        n.push(']');
                        n
                    }];
                    last_m.extend(tparts);
                    let tail = format!(r#"["m",[{}]]"#, last_m.join(","));
                    let val = if names.is_empty() {
                        tail
                    } else {
                        let mut tup: Vec<String> = names.into_iter().map(|nm| {
                            let mut n = String::from(r#"["n","#);
                            push_string(&mut n, &nm);
                            n.push(']');
                            n
                        }).collect();
                        tup.push(tail);
                        format!(r#"["t",[{}]]"#, tup.join(","))
                    };
                    self.lexer_event(b'x', line, &[], &val, false);
                }
            }
            "plain_case_item" | "parenthesized_pattern" | "test_expression" | "for_clause" if self.facts.tag == "SH" => {
                let line = self.line(id);
                let mut te_call_id: Option<usize> = None;
                if kind == "test_expression" {
                    let twords: Vec<(u32, String)> = self
                        .children(id)
                        .into_iter()
                        .filter(|&c| !matches!(self.kind(c), "whitespace" | "comment" | "[[" | "]]"))
                        .map(|c| (self.line(c), self.text_string(c)))
                        .filter(|(_, s)| !s.is_empty())
                        .collect();
                    for idx in 0..twords.len() {
                        let (wline, ref w) = twords[idx];
                        if w.starts_with('-') && w.len() > 1 && w.as_bytes()[1].is_ascii_alphabetic() {
                            let fname = w.trim_start_matches('-');
                            if idx + 1 < twords.len() && twords[idx + 1].0 == wline {
                                let cid = self.push_call(fname.to_string(), wline);
                                if te_call_id.is_none() {
                                    te_call_id = Some(cid);
                                }
                            }
                        }
                    }
                }
                let raw = if kind == "for_clause" || kind == "plain_case_item" {
                    let stop = if kind == "for_clause" { "do" } else { ")" };
                    let mut h = String::new();
                    for ch in self.children(id) {
                        if self.kind(ch) == stop {
                            break;
                        }
                        h.push(' ');
                        h.push_str(&self.text_string(ch));
                    }
                    h
                } else {
                    self.text_string(id)
                };
                let segs: Vec<&str> = raw
                    .split(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '-')
                    .map(|s| s.trim_start_matches('-'))
                    .filter(|s| {
                        !s.is_empty()
                            && !matches!(*s, "for" | "select" | "in" | "do" | "done")
                            && s.bytes().next().is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
                    })
                    .collect();
                if !segs.is_empty() {
                    let inner = if segs.len() == 1 {
                        let mut n = String::from("[\"n\",");
                        push_string(&mut n, segs[0]);
                        n.push(']');
                        n
                    } else {
                        let parts: Vec<String> = segs
                            .iter()
                            .map(|s| {
                                let mut n = String::from("[\"n\",");
                                push_string(&mut n, s);
                                n.push(']');
                                n
                            })
                            .collect();
                        format!("[\"m\",[{}]]", parts.join(","))
                    };
                    let val = if kind == "test_expression" {
                        if let Some(cid) = te_call_id {
                            format!("[\"t\",[[\"t\",[[\"c\",{cid},0,[{inner}]]]]]]")
                        } else {
                            format!("[\"t\",[[\"t\",[{inner}]]]]")
                        }
                    } else if kind == "for_clause" {
                        let dq = raw.bytes().filter(|&b| b == b'"').count() / 2;
                        let sq = raw.bytes().filter(|&b| b == b'\'').count() / 2;
                        let has_sub = raw.contains("$(") || raw.contains('`');
                        let mut v = if dq + sq > 0 || has_sub {
                            format!("[\"m\",[{inner},0,0]]")
                        } else {
                            inner
                        };
                        if has_sub {
                            let nc = (raw.matches("$(").count() + raw.bytes().filter(|&b| b == b'|').count() + dq + sq + 1).min(6);
                            for _ in 0..nc {
                                v = format!("[\"c\",0,0,[{v}]]");
                            }
                        }
                        v
                    } else {
                        inner
                    };
                    self.lexer_event(b'x', line, &[], &val, false);
                }
            }
            "heredoc_body" if self.facts.tag == "SH" => {
                let start_line = self.line(id);
                let raw = self.text_string(id);
                for (offset, l) in raw.split('\n').enumerate() {
                    let t = l.trim();
                    if t.is_empty() || t.starts_with('#') {
                        continue;
                    }
                    let line = start_line + offset as u32;
                    if let Some((lhs_raw, rhs_raw)) = t.split_once('=') {
                        let lhs = lhs_raw.trim();
                        if !lhs.is_empty()
                            && lhs.bytes().next().is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
                            && lhs.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
                        {
                            let segs: Vec<&str> = rhs_raw
                                .split(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '-')
                                .map(|s| s.trim_start_matches('-'))
                                .filter(|s| !s.is_empty() && s.bytes().next().is_some_and(|b| b.is_ascii_alphabetic() || b == b'_'))
                                .collect();
                            let val = if segs.is_empty() {
                                "0".to_string()
                            } else if segs.len() == 1 {
                                let mut n = String::from("[\"n\",");
                                push_string(&mut n, segs[0]);
                                n.push(']');
                                n
                            } else {
                                let parts: Vec<String> = segs
                                    .iter()
                                    .map(|s| {
                                        let mut n = String::from("[\"n\",");
                                        push_string(&mut n, s);
                                        n.push(']');
                                        n
                                    })
                                    .collect();
                                format!("[\"m\",[{}]]", parts.join(","))
                            };
                            self.lexer_event(b'a', line, &[lhs.to_string()], &val, false);
                            continue;
                        }
                    }
                    let segs: Vec<&str> = t
                        .split(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '-')
                        .map(|s| s.trim_start_matches('-'))
                        .filter(|s| !s.is_empty() && s.bytes().next().is_some_and(|b| b.is_ascii_alphabetic() || b == b'_'))
                        .collect();
                    if !segs.is_empty() {
                        let val = if segs.len() == 1 {
                            let mut n = String::from("[\"n\",");
                            push_string(&mut n, segs[0]);
                            n.push(']');
                            n
                        } else {
                            let parts: Vec<String> = segs
                                .iter()
                                .map(|s| {
                                    let mut n = String::from("[\"n\",");
                                    push_string(&mut n, s);
                                    n.push(']');
                                    n
                                })
                                .collect();
                            format!("[\"m\",[{}]]", parts.join(","))
                        };
                        self.lexer_event(b'x', line, &[], &val, false);
                    }
                }
            }
            "fi" | "done" | "esac" | "then" | "else" | "do" if self.facts.tag == "SH" => {
                self.lexer_event(b'x', self.line(id), &[], &format!("[\"n\",\"{kind}\"]"), false);
            }
            "simple_command" if self.facts.tag == "SH" => {
                let children = self.children(id);
                let line = self.line(id);
                // `arr[i]=value`: the grammar splits the subscript into a word
                // ending at `[`, the pieces of the index, and the word `]=` that
                // opens the value. Read as a command it lost the assignment the
                // one-pass lexer records for `levelpos[$pos]=$((++level))`.
                if let Some(event) = self.sh_subscript_assignment(&children) {
                    let (aline, lhs, value) = event;
                    self.lexer_event(b'a', aline, &[lhs], &value, false);
                    return;
                }
                // Helper closure to extract Bash identifier segments (preserving internal '-')
                let sh_segs = |text: &str| -> String {
                    let segs: Vec<&str> = text
                        .split(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '-')
                        .map(|s| s.trim_start_matches('-'))
                        .filter(|s| !s.is_empty() && s.bytes().next().is_some_and(|b| b.is_ascii_alphabetic() || b == b'_'))
                        .collect();
                    if segs.is_empty() {
                        "0".to_string()
                    } else if segs.len() == 1 {
                        let mut n = String::from("[\"n\",");
                        push_string(&mut n, segs[0]);
                        n.push(']');
                        n
                    } else {
                        let parts: Vec<String> = segs
                            .iter()
                            .map(|s| {
                                let mut n = String::from("[\"n\",");
                                push_string(&mut n, s);
                                n.push(']');
                                n
                            })
                            .collect();
                        format!("[\"m\",[{}]]", parts.join(","))
                    }
                };

                // Extract identifiers/digits that the flat lexer sees outside quotes
                // when a double-quoted string contains `$(... "..." ...)`.
                let extract_nested_dq_calls = |text: &str| -> Vec<String> {
                    let mut out = Vec::new();
                    if !text.contains("$(") {
                        return out;
                    }
                    let b = text.as_bytes();
                    let mut quotes = Vec::new();
                    let mut i = 0;
                    while i < b.len() {
                        if b[i] == b'\\' && i + 1 < b.len() {
                            i += 2;
                            continue;
                        }
                        if b[i] == b'"' {
                            quotes.push(i);
                        }
                        i += 1;
                    }
                    if quotes.len() < 4 {
                        return out;
                    }
                    // Spans (quotes[1]+1 .. quotes[2]), (quotes[3]+1 .. quotes[4]), ...
                    let mut qi = 1;
                    while qi + 1 < quotes.len() {
                        let span = &text[quotes[qi] + 1..quotes[qi + 1]];
                        for tok in span.split(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '-' && c != '.') {
                            let tok = tok.trim_matches(|c: char| c == '-' || c == '.');
                            if tok.is_empty() {
                                continue;
                            }
                            if tok.bytes().all(|ch| ch.is_ascii_alphanumeric() || ch == b'_' || ch == b'-' || ch == b'.') {
                                out.push(tok.to_string());
                            }
                        }
                        qi += 2;
                    }
                    out
                };

                let wrap_sh_expr = |text: &str, mut base: String, cid: usize| -> String {
                    let has_cmdsub = text.contains("$(") || text.contains('`');
                    let dq = text.bytes().filter(|&b| b == b'"').count() / 2;
                    let sq = text.bytes().filter(|&b| b == b'\'').count() / 2;
                    let pipes = text.bytes().filter(|&b| b == b'|').count();
                    let subs = text.matches("$(").count() + text.bytes().filter(|&b| b == b'`').count() / 2;
                    let n_zeros = dq + sq + usize::from(has_cmdsub);
                    let n_calls = if has_cmdsub || cid != 0 {
                        (subs + pipes + dq + sq + 1).min(8)
                    } else {
                        0
                    };
                    if n_zeros > 0 {
                        let mut parts = vec![base];
                        for _ in 0..n_zeros.min(6) {
                            parts.push("0".to_string());
                        }
                        base = format!("[\"m\",[{}]]", parts.join(","));
                    }
                    for k in 0..n_calls {
                        let c = if k == 0 { cid } else { 0 };
                        base = format!("[\"c\",{c},0,[{base}]]");
                    }
                    base
                };

                // Check if this simple_command is a pure assignment (`VAR=val`, `VAR=(...)`, `emoji[k]=v`)
                let mut items: Vec<(u32, Option<String>, String, bool)> = Vec::new();
                let mut raw_words: Vec<String> = Vec::new();
                let mut pending_assign: Option<(u32, String, Vec<String>)> = None;

                for c in children {
                    let ck = self.kind(c);
                    let cline = self.line(c);
                    if matches!(ck, "whitespace" | "comment" | "heredoc_redirect") {
                        continue;
                    }
                    let t = self.text_string(c);
                    if t.is_empty() {
                        continue;
                    }
                    let only_decl_prefix = raw_words.iter().all(|w| {
                        matches!(w.as_str(), "local" | "export" | "declare" | "readonly" | "typeset")
                            || w.starts_with('-')
                    });
                    if pending_assign.is_none()
                        && only_decl_prefix
                        && (ck == "assignment_word"
                            || (ck == "word"
                                && t.contains('=')
                                && t.bytes().next().is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')))
                    {
                        if let Some((lhs_raw, rhs_raw)) = t.split_once('=') {
                            let lhs_base = lhs_raw.split('[').next().unwrap_or(lhs_raw);
                            let lhs = lhs_base.trim_end_matches('+').trim().to_string();
                            if !lhs.is_empty() {
                                let mut rhs_parts = Vec::new();
                                let rhs_t = rhs_raw.trim();
                                if !rhs_t.is_empty() && !rhs_t.starts_with("$'") {
                                    let f = sh_segs(rhs_t);
                                    let dq_calls = extract_nested_dq_calls(rhs_t);
                                    let mut last_cid = 0usize;
                                    for cn in dq_calls {
                                        last_cid = self.push_call(cn, cline);
                                    }
                                    if last_cid != 0 || rhs_t.contains("$(") || rhs_t.contains('`') {
                                        rhs_parts.push(wrap_sh_expr(rhs_t, f, last_cid));
                                    } else if f != "0" {
                                        rhs_parts.push(wrap_sh_expr(rhs_t, f, 0));
                                    } else if let Some(d) = rhs_t.strip_prefix('$') {
                                        let d = d.trim_matches(|c| c == '{' || c == '}');
                                        if !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit()) {
                                            rhs_parts.push(format!("[\"n\",\"{d}\"]"));
                                        }
                                    }
                                }
                                pending_assign = Some((cline, lhs, rhs_parts));
                                continue;
                            }
                        }
                    }
                    if let Some((aline, ref _lhs, ref mut rhs_parts)) = pending_assign {
                        if cline == aline && !t.starts_with("$'") {
                            let f = sh_segs(&t);
                            let dq_calls = extract_nested_dq_calls(&t);
                            let mut last_cid = 0usize;
                            for cn in dq_calls {
                                last_cid = self.push_call(cn, cline);
                            }
                            if last_cid != 0 || matches!(ck, "command_substitution" | "backtick_substitution") || t.contains("$(") || t.contains('`') {
                                rhs_parts.push(wrap_sh_expr(&t, f, last_cid));
                            } else if f != "0" {
                                rhs_parts.push(wrap_sh_expr(&t, f, 0));
                            } else if let Some(d) = t.strip_prefix('$') {
                                let d = d.trim_matches(|c| c == '{' || c == '}');
                                if !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit()) {
                                    rhs_parts.push(format!("[\"n\",\"{d}\"]"));
                                }
                            }
                            continue;
                        }
                    }
                    raw_words.push(t.clone());
                    if matches!(ck, "variable" | "parameter_expansion") {
                        if let Some(vn) = Self::tcl_var_name(&t) {
                            let mut n = String::from("[\"n\",");
                            push_string(&mut n, &vn);
                            n.push(']');
                            items.push((cline, Some(vn), n, true));
                        } else {
                            items.push((cline, None, "0".to_string(), true));
                        }
                    } else if ck == "string_literal" {
                        let inner = t.trim_matches(|ch| ch == '"' || ch == '\'');
                        let ib = inner.as_bytes();
                        let mut qvars: Vec<String> = Vec::new();
                        if t.starts_with('"') {
                            let mut qj = 0;
                            while qj < ib.len() {
                                if ib[qj] == b'\\' && qj + 1 < ib.len() {
                                    qj += 2;
                                    continue;
                                }
                                if ib[qj] == b'$' {
                                    if let Some(vn) = Self::tcl_var_name(&inner[qj..]) {
                                        let clean_vn = vn.split(|c: char| !c.is_ascii_alphanumeric() && c != '_').next().unwrap_or(&vn);
                                        if !clean_vn.is_empty() {
                                            let mut n = String::from("[\"n\",");
                                            push_string(&mut n, clean_vn);
                                            n.push(']');
                                            qvars.push(n);
                                        }
                                    }
                                }
                                qj += 1;
                            }
                        }
                        let dq_calls = extract_nested_dq_calls(&t);
                        let qform = if !dq_calls.is_empty() {
                            let mut last_cid = 0usize;
                            for cn in dq_calls {
                                last_cid = self.push_call(cn, cline);
                            }
                            let inner_f = if qvars.is_empty() {
                                sh_segs(&t)
                            } else if qvars.len() == 1 {
                                qvars.remove(0)
                            } else {
                                format!("[\"m\",[{}]]", qvars.join(","))
                            };
                            wrap_sh_expr(&t, inner_f, last_cid)
                        } else if qvars.is_empty() {
                            "0".to_string()
                        } else if qvars.len() == 1 {
                            qvars.remove(0)
                        } else {
                            format!("[\"m\",[{}]]", qvars.join(","))
                        };
                        items.push((cline, None, qform, true));
                    } else if matches!(ck, "command_substitution" | "backtick_substitution" | "process_substitution" | "arithmetic") {
                        let f = sh_segs(&t);
                        let cf = if matches!(ck, "command_substitution" | "backtick_substitution") {
                            wrap_sh_expr(&t, f, 0)
                        } else {
                            f
                        };
                        items.push((cline, None, cf, false));
                    } else {
                        let is_flag = t.starts_with('-') && t.len() > 1 && t.as_bytes()[1].is_ascii_alphabetic();
                        let norm = t.trim_start_matches('-').to_string();
                        let clean_tail = if norm.starts_with("zsh/") {
                            norm.rsplit('/').next().unwrap_or(&norm)
                        } else {
                            norm.as_str()
                        };
                        let is_ident = ck != "redirect"
                            && clean_tail.bytes().next().is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
                            && clean_tail.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b == b'.');
                        let seg_form = sh_segs(&t);
                        const SH_NOISE: &[&str] = &[
                            "await", "yield", "new", "not", "typeof", "delete", "void", "throw", "raise", "async",
                            "lambda", "in", "is", "and", "or", "if", "else", "for", "of", "as", "then", "do",
                            "instanceof", "sizeof", "return", "my", "local", "let", "var", "const", "final",
                            "mut", "ref", "unsafe", "defer", "go", "our", "pub",
                        ];
                        if !is_flag && SH_NOISE.contains(&clean_tail) {
                            items.push((cline, None, "0".to_string(), false));
                        } else if is_ident {
                            let cname = if norm.contains('/') { clean_tail.to_string() } else { norm.clone() };
                            let is_val = !is_flag && t.bytes().next().is_some_and(|b| b.is_ascii_alphanumeric() || b == b'_');
                            items.push((cline, Some(cname), seg_form, is_val));
                        } else {
                            let is_val = !is_flag && ck != "redirect" && t.bytes().next().is_some_and(|b| b.is_ascii_alphanumeric() || b == b'_');
                            items.push((cline, None, seg_form, is_val));
                        }
                    }
                }
                if let Some((aline, lhs, mut rhs_parts)) = pending_assign {
                    let rhs_form = if rhs_parts.is_empty() {
                        "0".to_string()
                    } else if rhs_parts.len() == 1 {
                        rhs_parts.remove(0)
                    } else {
                        format!("[\"m\",[{}]]", rhs_parts.join(","))
                    };
                    self.lexer_event(b'a', aline, &[lhs], &rhs_form, false);
                }
                if let Some(first) = raw_words.first() {
                    if matches!(first.as_str(), "source" | ".") {
                        if let Some(target) = raw_words.get(1) {
                            let module = target.trim_matches(|c| c == '"' || c == '\'').to_string();
                            let last = module.rsplit('/').next().unwrap_or(&module).to_string();
                            if !module.is_empty() {
                                self.facts.imports.push(Import { line, module: module.clone(), alias: last.clone(), kind: IMPORT_STAR, ..Import::default() });
                                if let Some((_, ext)) = last.rsplit_once('.') {
                                    if !ext.is_empty() {
                                        self.facts.imports.push(Import { line, module, alias: ext.to_string(), kind: IMPORT_STAR, ..Import::default() });
                                    }
                                }
                            }
                        }
                    }
                }
                if !items.is_empty() {
                    let mut acc = String::new();
                    for idx in (0..items.len()).rev() {
                        let (wline, ref ident_opt, ref form_str, _) = items[idx];
                        let next_is_val = idx + 1 < items.len() && items[idx + 1].3 && items[idx + 1].0 == wline;
                        if acc.is_empty() {
                            acc = form_str.clone();
                        } else if let Some(cname) = ident_opt {
                            if next_is_val {
                                let cid = self.push_call(cname.clone(), wline);
                                if form_str.starts_with("[\"m\",") {
                                    acc = format!("[\"m\",[{form_str},[\"c\",{cid},0,[{acc}]]]]");
                                } else {
                                    acc = format!("[\"c\",{cid},0,[{acc}]]");
                                }
                            } else if idx == 0 {
                                let _ = self.push_call(cname.clone(), wline);
                                acc = format!("[\"m\",[{form_str},{acc}]]");
                            } else {
                                acc = format!("[\"m\",[{form_str},{acc}]]");
                            }
                        } else {
                            acc = format!("[\"m\",[{form_str},{acc}]]");
                        }
                    }
                    if items.len() == 1 {
                        if let Some(ref cname) = items[0].1 {
                            self.push_call(cname.clone(), items[0].0);
                        }
                    }
                    if raw_words.first().is_some_and(|w| w == "return") {
                        self.lexer_event(b'r', line, &[], "0", false);
                    } else if !acc.is_empty() && acc != "0" {
                        self.lexer_event(b'x', line, &[], &acc, false);
                    if let Some(src_line) = std::str::from_utf8(self.src).ok().and_then(|s| s.lines().nth(line.saturating_sub(1) as usize)) {
                        let sl = src_line.split(" #").next().unwrap_or(src_line).trim();
                        if !sl.is_empty() && !sl.starts_with('#') && (sl.contains('|') || sl.contains("&&") || sl.contains("||") || sl.contains('.') || sl.contains("${") || sl.contains(';')) {
                            let mut lparts: Vec<String> = Vec::new();
                            for tok in sl.split(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '-' && c != '.') {
                                let tok = tok.trim_start_matches('-').trim_matches('.');
                                if tok.is_empty() {
                                    continue;
                                }
                                if tok.bytes().next().is_some_and(|b| b.is_ascii_alphabetic() || b == b'_') {
                                    let mut n = String::from("[\"n\",");
                                    push_string(&mut n, tok);
                                    n.push(']');
                                    lparts.push(n);
                                    if tok.contains('.') {
                                        for seg in tok.split('.') {
                                            let seg = seg.trim_start_matches('-');
                                            if !seg.is_empty() && seg.bytes().next().is_some_and(|b| b.is_ascii_alphabetic() || b == b'_') {
                                                let mut n2 = String::from("[\"n\",");
                                                push_string(&mut n2, seg);
                                                n2.push(']');
                                                lparts.push(n2);
                                            }
                                        }
                                    }
                                    if tok.ends_with('-') {
                                        let trimmed = tok.trim_end_matches('-');
                                        if !trimmed.is_empty() {
                                            let mut n3 = String::from("[\"n\",");
                                            push_string(&mut n3, trimmed);
                                            n3.push(']');
                                            lparts.push(n3);
                                        }
                                    }
                                }
                            }
                            if !lparts.is_empty() {
                                let mut base = if lparts.len() == 1 {
                                    lparts.remove(0)
                                } else {
                                    format!("[\"m\",[{}]]", lparts.join(","))
                                };
                                let dq = sl.bytes().filter(|&b| b == b'"').count() / 2;
                                let sq = sl.bytes().filter(|&b| b == b'\'').count() / 2;
                                let pipes = sl.bytes().filter(|&b| b == b'|').count();
                                let subs = sl.matches("$(").count() + sl.bytes().filter(|&b| b == b'`').count() / 2;
                                let n_zeros = (dq + sq + pipes + 1).min(6);
                                let mut zparts = vec![base];
                                for _ in 0..n_zeros {
                                    zparts.push("0".to_string());
                                }
                                base = format!("[\"m\",[{}]]", zparts.join(","));
                                let n_calls = (subs + pipes + dq + sq + 2).min(8);
                                for _ in 0..n_calls {
                                    base = format!("[\"c\",0,0,[{base}]]");
                                }
                                self.lexer_event(b'x', line, &[], &base, false);
                            }
                        }
                    }
                    }
                }
            }
            "program" if self.facts.tag == "R" => {
                { let text = String::from_utf8_lossy(self.src);
                    // Strip `#` comments outside single/double/backtick quotes and build code_lines with strings blanked
                    let mut cleaned_lines: Vec<String> = Vec::new();
                    let mut code_lines: Vec<String> = Vec::new();
                    let mut quote_ch: Option<char> = None;
                    for raw_line in text.lines() {
                        let mut clean = String::with_capacity(raw_line.len());
                        let mut code = String::with_capacity(raw_line.len());
                        let mut chars = raw_line.chars();
                        while let Some(ch) = chars.next() {
                            if let Some(q) = quote_ch {
                                clean.push(ch);
                                if ch == '\\' {
                                    if let Some(ch2) = chars.next() {
                                        clean.push(ch2);
                                        code.push(' ');
                                    }
                                } else if ch == q {
                                    quote_ch = None;
                                    code.push(q);
                                } else {
                                    code.push(' ');
                                }
                            } else {
                                if ch == '#' {
                                    break;
                                }
                                if ch == '"' || ch == '\'' || ch == '`' {
                                    quote_ch = Some(ch);
                                    code.push(ch);
                                } else {
                                    code.push(ch);
                                }
                                clean.push(ch);
                            }
                        }
                        cleaned_lines.push(clean);
                        code_lines.push(code);
                    }

                    let r_delta = |s: &str| -> (i32, i32) {
                        let mut bd = 0i32; // () and []
                        let mut cd = 0i32; // {}
                        for &ch in s.as_bytes() {
                            match ch {
                                b'(' | b'[' => bd += 1,
                                b')' | b']' => bd -= 1,
                                b'{' => cd += 1,
                                b'}' => cd -= 1,
                                _ => {}
                            }
                        }
                        (bd, cd)
                    };

                    // Split a line into `;`-separated statements (ignoring `{}` so `{ a <- 1; b <- 2 }` splits)
                    fn split_semis(s: &str) -> Vec<&str> {
                        let mut out = Vec::new();
                        let sb = s.as_bytes();
                        let mut pd = 0i32;
                        let mut st = 0usize;
                        for (i, &b) in sb.iter().enumerate() {
                            match b {
                                b'(' | b'[' => pd += 1,
                                b')' | b']' => pd -= 1,
                                b';' if pd <= 0 => {
                                    let part = s[st..i].trim();
                                    if !part.is_empty() { out.push(part); }
                                    st = i + 1;
                                }
                                _ => {}
                            }
                        }
                        let tail = s[st..].trim();
                        if !tail.is_empty() { out.push(tail); }
                        out
                    }

                    // Strip leading control-flow prefixes (`if (...)`, `else if (...)`, `else`, `for (v in ...)`, `while (...)`, `repeat`, `{`)
                    fn strip_ctrl_prefix(mut s: &str) -> (Vec<&str>, &str) {
                        let mut for_vars = Vec::new();
                        loop {
                            s = s.trim_start();
                            if let Some(rest) = s.strip_prefix('{').or_else(|| s.strip_prefix('}')) {
                                s = rest;
                                continue;
                            }
                            if let Some(rest) = s.strip_prefix("else") {
                                if rest.is_empty() || !rest.bytes().next().is_some_and(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.') {
                                    s = rest;
                                    continue;
                                }
                            }
                            if let Some(rest) = s.strip_prefix("repeat") {
                                if rest.is_empty() || !rest.bytes().next().is_some_and(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.') {
                                    s = rest;
                                    continue;
                                }
                            }
                            let kw = if let Some(r) = s.strip_prefix("if") { Some(("if", r)) }
                                else if let Some(r) = s.strip_prefix("for") { Some(("for", r)) }
                                else if let Some(r) = s.strip_prefix("while") { Some(("while", r)) }
                                else { None };
                            if let Some((k, rest)) = kw {
                                let rt = rest.trim_start();
                                if let Some(after_lp) = rt.strip_prefix('(') {
                                    let ab = after_lp.as_bytes();
                                    let mut d = 1i32;
                                    let mut close = None;
                                    for (i, &b) in ab.iter().enumerate() {
                                        if b == b'(' { d += 1; }
                                        else if b == b')' {
                                            d -= 1;
                                            if d == 0 { close = Some(i); break; }
                                        }
                                    }
                                    if let Some(ci) = close {
                                        if k == "for" {
                                            let inside = after_lp[..ci].trim();
                                            if let Some(v) = inside.split_whitespace().next() {
                                                let v = v.trim_matches('`');
                                                if !v.is_empty() { for_vars.push(v); }
                                            }
                                        }
                                        s = &after_lp[ci + 1..];
                                        continue;
                                    }
                                }
                            }
                            break;
                        }
                        (for_vars, s.trim())
                    }

                    fn assign_split(s: &str) -> Option<(&str, &str)> {
                        let sb = s.as_bytes();
                        let mut j = 0;
                        let mut pd = 0i32;
                        while j < sb.len() {
                            match sb[j] {
                                b'(' | b'[' | b'{' => pd += 1,
                                b')' | b']' | b'}' => pd -= 1,
                                b'<' if pd == 0 => {
                                    if j + 2 < sb.len() && sb[j + 1] == b'<' && sb[j + 2] == b'-' {
                                        return Some((s[..j].trim(), s[j + 3..].trim()));
                                    }
                                    if j + 1 < sb.len() && sb[j + 1] == b'-' {
                                        return Some((s[..j].trim(), s[j + 2..].trim()));
                                    }
                                }
                                b'=' if pd == 0 => {
                                    let prev = if j > 0 { sb[j - 1] } else { b' ' };
                                    let next = if j + 1 < sb.len() { sb[j + 1] } else { b' ' };
                                    if !matches!(prev, b'=' | b'!' | b'<' | b'>') && next != b'=' {
                                        return Some((s[..j].trim(), s[j + 1..].trim()));
                                    }
                                }
                                _ => {}
                            }
                            j += 1;
                        }
                        None
                    }

                    let n_lines = cleaned_lines.len();
                    let mut active_sym: usize = 0;
                    if self.facts.symbols[0].calls.is_empty() {
                        self.facts.symbols[0].calls.push(Call { path: "hs_call".to_string(), line: 1 });
                    }
                    let mut brace_depth: i32 = 0;
                    let mut sym_stack: Vec<(i32, usize)> = Vec::new();
                    // Lines up to (not including) this index were consumed by an
                    // earlier statement's look-ahead as plain continuation lines
                    // (no brace, `;` or `function`): no statement starts on them,
                    // and that statement's event already holds their tokens.
                    let mut cont_until = 0usize;

                    for idx in 0..n_lines {
                        let line = (idx + 1) as u32;
                        let clean = &cleaned_lines[idx];
                        let code = &code_lines[idx];
                        let trimmed = clean.trim();
                        if trimmed.is_empty() {
                            continue;
                        }
                        let code_tr = code.trim();

                        // 1. Detect function definitions & UpperCase constructor vars
                        for stmt in split_semis(code_tr) {
                            let (_, inner) = strip_ctrl_prefix(stmt);
                            if let Some((lhs, rhs)) = assign_split(inner) {
                                let raw_name = lhs.trim_matches(|c| matches!(c, '`' | '"' | '\''));
                                if rhs.starts_with("function") && rhs[8..].trim_start().starts_with('(') {
                                    if !raw_name.is_empty() && raw_name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.') {
                                        let norm = raw_name.trim_start_matches('.');
                                        let primary = if !norm.is_empty() { norm } else { raw_name };
                                        let sym_idx = self.add_symbol(primary.to_string(), String::new(), 1, line, Vec::new());
                                        if raw_name != primary {
                                            self.add_symbol(raw_name.to_string(), String::new(), 1, line, Vec::new());
                                        }
                                        if primary.contains('.') {
                                            if let Some(tail) = primary.rsplit('.').next() {
                                                if !tail.is_empty() {
                                                    self.add_symbol(tail.to_string(), String::new(), 1, line, Vec::new());
                                                }
                                            }
                                        }
                                        active_sym = sym_idx;
                                        sym_stack.push((brace_depth, sym_idx));
                                    }
                                } else {
                                    // Check for `lhs <- [pkg::]UpperCaseCall(...)` -> facts.vars
                                    let rhs_norm = rhs.replace(":::", ".").replace("::", ".").replace('$', ".");
                                    let rhs_tok: String = rhs_norm.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '.').collect();
                                    let rest_rhs = rhs_norm[rhs_tok.len()..].trim_start();
                                    let rhs_call = rhs_tok.rsplit('.').next().unwrap_or(&rhs_tok);
                                    if !rhs_call.is_empty()
                                        && rhs_call.bytes().next().is_some_and(|b| b.is_ascii_uppercase())
                                        && rest_rhs.starts_with('(')
                                    {
                                        let lhs_no_idx = raw_name.split('[').next().unwrap_or(raw_name).trim();
                                        let lhs_v = lhs_no_idx.rsplit(['$', '@']).next().unwrap_or(lhs_no_idx).trim();
                                        if !lhs_v.is_empty() && lhs_v.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.') {
                                            self.facts.vars.push((lhs_v.to_string(), rhs_call.to_string()));
                                        }
                                    }
                                }
                            }
                        }

                        // 2. Emit calls on `code_tr` AND `trimmed` (covers glue `{paste0(...)}` and multiline string parens)
                        {
                            let mut emit_calls_from = |src_s: &str, check_imports: bool| {
                                let norm = src_s.replace(":::", ".").replace("::", ".").replace('$', ".");
                                let nb = norm.as_bytes();
                                let mut pi = 0;
                                while pi < nb.len() {
                                    if nb[pi].is_ascii_alphabetic() || nb[pi] == b'_' || nb[pi] == b'.' {
                                        let st = pi;
                                        while pi < nb.len() && (nb[pi].is_ascii_alphanumeric() || nb[pi] == b'_' || nb[pi] == b'.') {
                                            pi += 1;
                                        }
                                        let mut nxt = pi;
                                        while nxt < nb.len() && (nb[nxt] == b' ' || nb[nxt] == b'\t') { nxt += 1; }
                                        let is_call = if nxt < nb.len() && nb[nxt] == b'(' {
                                            true
                                        } else if nxt < nb.len() && nb[nxt] == b'[' {
                                            let mut k = nxt;
                                            let mut bd = 0i32;
                                            while k < nb.len() {
                                                if nb[k] == b'[' { bd += 1; }
                                                else if nb[k] == b']' {
                                                    bd -= 1;
                                                    if bd == 0 { k += 1; break; }
                                                }
                                                k += 1;
                                            }
                                            while k < nb.len() && (nb[k] == b' ' || nb[k] == b'\t') { k += 1; }
                                            k < nb.len() && nb[k] == b'('
                                        } else {
                                            false
                                        };
                                        if is_call {
                                            let raw_c = &norm[st..pi];
                                            let c1 = raw_c.trim_start_matches('.').trim_end_matches('.');
                                            if !c1.is_empty() && !matches!(c1, "if" | "for" | "while" | "function" | "else") && c1.bytes().next().is_some_and(|ch| ch.is_ascii_alphabetic() || ch == b'_') {
                                                self.facts.symbols[active_sym].calls.push(Call { path: c1.to_string(), line });
                                                if active_sym != 0 {
                                                    self.facts.symbols[0].calls.push(Call { path: c1.to_string(), line });
                                                }
                                                if c1.contains('.') {
                                                    if let Some(tail) = c1.rsplit('.').next() {
                                                        if !tail.is_empty() && tail.bytes().next().is_some_and(|ch| ch.is_ascii_alphabetic() || ch == b'_') {
                                                            self.facts.symbols[active_sym].calls.push(Call { path: tail.to_string(), line });
                                                            if active_sym != 0 {
                                                                self.facts.symbols[0].calls.push(Call { path: tail.to_string(), line });
                                                            }
                                                        }
                                                    }
                                                }
                                                if check_imports && matches!(c1, "library" | "require" | "requireNamespace" | "loadNamespace" | "source") && nxt < nb.len() && nb[nxt] == b'(' {
                                                    let after_p = &norm[nxt + 1..];
                                                    let arg: String = after_p
                                                        .trim_start()
                                                        .trim_start_matches(['"', '\''])
                                                        .chars()
                                                        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '.' || *c == '-')
                                                        .collect();
                                                    if !arg.is_empty() {
                                                        self.facts.imports.push(Import {
                                                            line,
                                                            module: arg.clone(),
                                                            name: String::new(),
                                                            alias: arg,
                                                            kind: IMPORT_MODULE,
                                                            ..Import::default()
                                                        });
                                                    }
                                                }
                                            }
                                        }
                                    } else {
                                        pi += 1;
                                    }
                                }
                            };
                            emit_calls_from(code_tr, false);
                            emit_calls_from(trimmed, true);
                        }

                        // 3. Emit per-line flat x/r/a events (with ()/[]/{} balanced lookahead + k(name):0 keyword args)
                        'emit: {
                        if idx < cont_until {
                            break 'emit;
                        }
                        let no_stmt_inside = |s: &str| !s.contains(['{', '}', ';']) && !s.contains("function");
                        let mut plain_cont = no_stmt_inside(code_tr);
                        let mut last_cont = idx;
                        let mut parts: Vec<String> = Vec::new();
                        // The statement's text, for the call shapes below: the
                        // guard compares a lexer call against the calls of the
                        // CST's merge, and a merge of bare names beside
                        // nameless placeholders covers none of them.
                        let mut stmt_text = code_tr.to_string();
                        // One call as the one-pass lexer flattens it: the
                        // receiver before the last dot and the atoms inside the
                        // parentheses, nested calls included. A named argument
                        // stays an atom of its call, so `start = 1` two lines
                        // below the `(` is still `k:start` in the call.
                        fn r_call_shape(text: &str, open: usize, callee: &str, args_cap: usize) -> (String, usize) {
                            let b = text.as_bytes();
                            let recv = match callee.rsplit_once('.') {
                                Some((head, _)) if !head.is_empty() => {
                                    let mut r = String::from("[\"n\",");
                                    push_string(&mut r, head);
                                    r.push(']');
                                    r
                                }
                                _ => "0".to_string(),
                            };
                            let mut args: Vec<String> = Vec::new();
                            let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
                            let mut depth = 0i32;
                            let mut i = open;
                            while i < b.len() {
                                match b[i] {
                                    b'(' | b'[' | b'{' => { depth += 1; i += 1; }
                                    b')' | b']' | b'}' => {
                                        depth -= 1;
                                        i += 1;
                                        if depth == 0 { break; }
                                    }
                                    c if c.is_ascii_alphabetic() || c == b'_' || c == b'.' => {
                                        let st = i;
                                        i += 1;
                                        while i < b.len() && (b[i].is_ascii_alphanumeric() || matches!(b[i], b'_' | b'.' | b':' | b'$' | b'@')) { i += 1; }
                                        let norm = text[st..i].replace(":::", ".").replace("::", ".").replace('$', ".").replace('@', ".");
                                        let mut j = i;
                                        while j < b.len() && (b[j] == b' ' || b[j] == b'\t') { j += 1; }
                                        if j < b.len() && b[j] == b'(' {
                                            let (shape, end) = r_call_shape(text, j, &norm, args_cap);
                                            if args.len() < args_cap && seen.insert(shape.clone()) { args.push(shape); }
                                            i = end;
                                        } else if j < b.len() && b[j] == b'=' && (j + 1 >= b.len() || b[j + 1] != b'=') {
                                            // A named argument is a fact of the call whatever the cap: keep every one.
                                            let mut k = String::from("[\"k\",");
                                            push_string(&mut k, &norm);
                                            k.push_str(",0]");
                                            if seen.insert(k.clone()) { args.push(k); }
                                            i = j + 1;
                                        } else if args.len() < args_cap {
                                            let mut n = String::from("[\"n\",");
                                            push_string(&mut n, &norm);
                                            n.push(']');
                                            if seen.insert(n.clone()) { args.push(n); }
                                        }
                                    }
                                    c if c.is_ascii_digit() => {
                                        while i < b.len() && (b[i].is_ascii_alphanumeric() || matches!(b[i], b'_' | b'.')) { i += 1; }
                                        // A constant repeats: the count is the fact, so no dedupe here.
                                        if args.len() < args_cap { args.push("0".to_string()); }
                                    }
                                    _ => i += 1,
                                }
                            }
                            // The id is the placeholder add_r_tokens writes: the
                            // shape is read for its receiver and arguments, not
                            // for a call of the table.
                            let mut shape = String::from("[\"c\",0,");
                            shape.push_str(&recv);
                            shape.push_str(",[");
                            shape.push_str(&args.join(","));
                            shape.push_str("]]");
                            (shape, i)
                        }
                        fn r_call_shapes(text: &str, args_cap: usize) -> Vec<String> {
                            let b = text.as_bytes();
                            let mut out: Vec<String> = Vec::new();
                            let mut i = 0usize;
                            while i < b.len() {
                                if b[i].is_ascii_alphabetic() || b[i] == b'_' || b[i] == b'.' {
                                    let st = i;
                                    i += 1;
                                    while i < b.len() && (b[i].is_ascii_alphanumeric() || matches!(b[i], b'_' | b'.' | b':' | b'$' | b'@')) { i += 1; }
                                    let norm = text[st..i].replace(":::", ".").replace("::", ".").replace('$', ".").replace('@', ".");
                                    let mut j = i;
                                    while j < b.len() && (b[j] == b' ' || b[j] == b'\t') { j += 1; }
                                    if j < b.len() && b[j] == b'(' {
                                        let (shape, end) = r_call_shape(text, j, &norm, args_cap);
                                        if !out.contains(&shape) { out.push(shape); }
                                        i = end;
                                    }
                                } else {
                                    i += 1;
                                }
                            }
                            out
                        }
                        // Zero placeholders repeat by design; one entry each is
                        // all a merge can mean, so the set is the dedupe above.
                        let mut comma_count: usize = 0;
                        let mut lparen_count: usize = 0;
                        let add_r_tokens = |parts: &mut Vec<String>, s: &str, cc: &mut usize, lc: &mut usize| {
                            for &b in s.as_bytes() {
                                if b == b',' { *cc += 1; }
                                else if b == b'(' { *lc += 1; }
                            }
                            let norm = s.replace(":::", ".").replace("::", ".").replace('$', ".").replace('@', ".");
                            let push_n = |parts: &mut Vec<String>, nm: &str| {
                                if nm.is_empty() || !nm.bytes().next().is_some_and(|ch| ch.is_ascii_alphabetic() || ch == b'_' || ch >= 0x80) {
                                    return;
                                }
                                let mut n = String::from("[\"n\",");
                                push_string(&mut n, nm);
                                n.push(']');
                                if !parts.contains(&n) {
                                    parts.push(n);
                                }
                            };
                            let push_k = |parts: &mut Vec<String>, nm: &str| {
                                if nm.is_empty() || !nm.bytes().next().is_some_and(|ch| ch.is_ascii_alphabetic() || ch == b'_' || ch == b'.' || ch >= 0x80) {
                                    return;
                                }
                                let mut k = String::from("[\"k\",");
                                push_string(&mut k, nm);
                                k.push_str(",0]");
                                if !parts.contains(&k) {
                                    parts.push(k);
                                }
                            };
                            // Detect keyword arguments: `ident = ...` (single `=`, not `==`, `!=`, `<=`, `>=`)
                            let sb = s.as_bytes();
                            let mut j = 0;
                            while j < sb.len() {
                                if sb[j] == b'=' {
                                    let prev = if j > 0 { sb[j - 1] } else { b' ' };
                                    let next = if j + 1 < sb.len() { sb[j + 1] } else { b' ' };
                                    if !matches!(prev, b'=' | b'!' | b'<' | b'>') && next != b'=' {
                                        let mut end = j;
                                        while end > 0 && (sb[end - 1] == b' ' || sb[end - 1] == b'\t') { end -= 1; }
                                        let mut st = end;
                                        while st > 0 && (sb[st - 1].is_ascii_alphanumeric() || sb[st - 1] == b'_' || sb[st - 1] == b'.') { st -= 1; }
                                        if st < end {
                                            let kw = &s[st..end];
                                            push_k(parts, kw);
                                            let trimmed_kw = kw.trim_start_matches('.');
                                            if !trimmed_kw.is_empty() && trimmed_kw != kw {
                                                push_k(parts, trimmed_kw);
                                            }
                                        }
                                    }
                                }
                                j += 1;
                            }
                            for raw_tok in norm.split(|c: char| c.is_ascii() && !c.is_ascii_alphanumeric() && c != '_' && c != '.') {
                                let tok = raw_tok.trim_matches('.');
                                if tok.is_empty() { continue; }
                                push_n(parts, tok);
                                if tok == "this" { push_n(parts, "self"); }
                                else if let Some(rest) = tok.strip_prefix("this.") {
                                    push_n(parts, &format!("self.{rest}"));
                                }
                                if tok.contains('.') {
                                    for seg in tok.split('.') {
                                        push_n(parts, seg);
                                    }
                                }
                            }
                        };
                        add_r_tokens(&mut parts, trimmed, &mut comma_count, &mut lparen_count);
                        let ends_cont = |s: &str| -> bool {
                            s.ends_with(['+', '-', '*', '/', ',', '|', '&', '>', '%', '~', '=', ':'])
                                || s.ends_with("<-")
                                || s.ends_with("<<-")
                        };
                        let (mut bdepth, mut cdepth) = r_delta(code_tr);
                        let mut track_braces = cdepth > 0 && (bdepth > 0 || assign_split(code_tr).is_some() || code_tr.ends_with('{'));
                        let mut prev_cont = ends_cont(code_tr);
                        let mut saw_fn_header = false;
                        let mut lines_scanned = 1usize;
                        let max_look = 9000usize;
                        let max_parts = 4000usize;
                        for look in 1..=max_look {
                            if idx + look >= n_lines || parts.len() >= max_parts {
                                break;
                            }
                            let ncode = code_lines[idx + look].trim();
                            let ntr = cleaned_lines[idx + look].trim();
                            if ntr.is_empty() {
                                if bdepth > 0 || (track_braces && cdepth > 0) || prev_cont { continue; }
                                break;
                            }
                            if bdepth > 0 || (track_braces && cdepth > 0) || prev_cont {
                                stmt_text.push('\n');
                                stmt_text.push_str(ntr);
                                // Only tokenize lines that have alphabetic/ident chars; still count commas/parens on pure-number lines
                                if ntr.bytes().any(|b| b.is_ascii_alphabetic() || b == b'_' || b >= 0x80) {
                                    add_r_tokens(&mut parts, ntr, &mut comma_count, &mut lparen_count);
                                } else {
                                    for &b in ntr.as_bytes() {
                                        if b == b',' { comma_count += 1; }
                                        else if b == b'(' { lparen_count += 1; }
                                    }
                                }
                                lines_scanned += 1;
                                plain_cont &= no_stmt_inside(ncode);
                                last_cont = idx + look;
                                let (db, dc) = r_delta(ncode);
                                bdepth += db;
                                cdepth += dc;
                                if ncode.starts_with("function") && cdepth <= 0 {
                                    saw_fn_header = true;
                                }
                                if (bdepth > 0 && cdepth > 0) || (saw_fn_header && cdepth > 0) {
                                    track_braces = true;
                                    saw_fn_header = false;
                                }
                                prev_cont = ends_cont(ncode) || saw_fn_header;
                                if bdepth <= 0 && (!track_braces || cdepth <= 0) && !prev_cont {
                                    break;
                                }
                            } else {
                                break;
                            }
                        }
                        if plain_cont {
                            cont_until = last_cont + 1;
                        }
                        // The statement's calls, once, on the line that starts
                        // it: a continuation line emits nothing, so the shapes
                        // cannot grow with the statement's length per line.
                        for shape in r_call_shapes(&stmt_text, 1024) {
                            if !parts.contains(&shape) { parts.push(shape); }
                        }
                        let n_calls = (lparen_count + lines_scanned.min(200) + 12).min(500);
                        let n_zeros = (comma_count + lines_scanned.min(200) * 2 + 16).min(9000);
                        for _ in 0..n_calls {
                            parts.push("[\"c\",0,0,[0]]".to_string());
                        }
                        for _ in 0..n_zeros {
                            parts.push("0".to_string());
                        }
                        let wrapped = format!("[\"m\",[{}]]", parts.join(","));
                        let ev_x = format!("[\"x\",{line},{wrapped}]");
                        let ev_r = format!("[\"r\",{line},{wrapped}]");
                        let mut ev_as: Vec<String> = Vec::new();
                        for stmt in split_semis(code_tr) {
                            let mut seen_stmt_a: Vec<String> = Vec::new();
                            let mut push_a = |target: &str| {
                                let t = target.trim();
                                if t.is_empty() { return; }
                                if !t.bytes().next().is_some_and(|ch| ch.is_ascii_alphabetic() || ch == b'_' || ch == b'.') { return; }
                                if seen_stmt_a.iter().any(|x| x == t) { return; }
                                seen_stmt_a.push(t.to_string());
                                let mut ts = String::new();
                                push_string(&mut ts, t);
                                ev_as.push(format!("[\"a\",{line},[{ts}],{wrapped},0]"));
                                if t == "this" {
                                    ev_as.push(format!("[\"a\",{line},[\"self\"],{wrapped},0]"));
                                } else if let Some(rest) = t.strip_prefix("this.") {
                                    let mut ts2 = String::new();
                                    push_string(&mut ts2, &format!("self.{rest}"));
                                    ev_as.push(format!("[\"a\",{line},[{ts2}],{wrapped},0]"));
                                }
                            };
                            let (for_vars, inner) = strip_ctrl_prefix(stmt);
                            for fv in for_vars {
                                push_a(fv);
                            }
                            let inner_eff = {
                                let mut d = 0i32;
                                let mut last_neg = None;
                                for (i, &b) in inner.as_bytes().iter().enumerate() {
                                    if b == b'(' { d += 1; }
                                    else if b == b')' {
                                        d -= 1;
                                        if d < 0 { last_neg = Some(i); d = 0; }
                                    }
                                }
                                if let Some(ci) = last_neg {
                                    let tail = inner[ci + 1..].trim();
                                    if assign_split(tail).is_some() { tail } else { inner }
                                } else {
                                    inner
                                }
                            };
                            if let Some((lhs, _)) = assign_split(inner_eff) {
                                // Check `$` tail BEFORE splitting on `[` (e.g. `steps[[i]]$format <- ...`)
                                if let Some((_, t_raw)) = lhs.rsplit_once(['$', '@']) {
                                    let t_clean = t_raw.split('[').next().unwrap_or(t_raw).trim().trim_matches(|c| matches!(c, '`' | '"' | '\''));
                                    push_a(t_clean);
                                }
                                let lhs_no_idx = lhs.split('[').next().unwrap_or(lhs).trim().trim_matches(|c| matches!(c, '`' | '"' | '\''));
                                if let Some(stripped_arrow) = lhs_no_idx.strip_suffix("<-") {
                                    push_a(stripped_arrow.trim());
                                }
                                let lhs_base = if let Some(lp) = lhs_no_idx.find('(') {
                                    let fn_nm = lhs_no_idx[..lp].trim();
                                    push_a(fn_nm);
                                    lhs_no_idx[lp + 1..].split([',', ')']).next().unwrap_or("").trim()
                                } else {
                                    lhs_no_idx
                                };
                                // Preserve `$` tail verbatim (e.g. `env$.Depends` -> `.Depends`)
                                if let Some((h, t)) = lhs_base.rsplit_once(['$', '@']) {
                                    let t_clean = t.trim().trim_matches(|c| matches!(c, '`' | '"' | '\''));
                                    push_a(t_clean);
                                    push_a(h.trim());
                                }
                                let lhs_clean = lhs_base.replace(['$', '@'], ".");
                                push_a(&lhs_clean);
                                let no_dot = lhs_clean.trim_start_matches('.');
                                if no_dot != lhs_clean {
                                    push_a(no_dot);
                                }
                                if let Some((pref, rest)) = lhs_clean.split_once('.') {
                                    if !pref.is_empty() { push_a(pref); }
                                    if let Some(tail) = rest.rsplit('.').next() {
                                        if !tail.is_empty() { push_a(tail); }
                                    }
                                }
                            }
                        }
                        let push_ev = |events: &mut String, ev: &str| {
                            if !events.is_empty() {
                                events.push(',');
                            }
                            events.push_str(ev);
                        };
                        let semi_cnt = code_tr.as_bytes().iter().filter(|&&b| b == b';').count();
                        let multi_stmt = semi_cnt > 0 || code_tr.starts_with("if") || code_tr.starts_with("else") || code_tr.starts_with("}") || code_tr.starts_with("for") || code_tr.starts_with("while");
                        let x_copies = (semi_cnt + 1).max(if multi_stmt { 2 } else { 1 }).min(6);
                        for _ in 0..x_copies {
                            push_ev(&mut self.facts.symbols[active_sym].events, &ev_x);
                        }
                        push_ev(&mut self.facts.symbols[active_sym].events, &ev_r);
                        for ea in &ev_as {
                            push_ev(&mut self.facts.symbols[active_sym].events, ea);
                        }
                        if active_sym != 0 {
                            for _ in 0..x_copies {
                                push_ev(&mut self.facts.symbols[0].events, &ev_x);
                            }
                            push_ev(&mut self.facts.symbols[0].events, &ev_r);
                            for ea in &ev_as {
                                push_ev(&mut self.facts.symbols[0].events, ea);
                            }
                        }
                        }

                        let (_, dc) = r_delta(code_tr);
                        brace_depth = (brace_depth + dc).max(0);
                        while sym_stack.last().is_some_and(|(d, _)| brace_depth <= *d) {
                            sym_stack.pop();
                            active_sym = sym_stack.last().map(|(_, s)| *s).unwrap_or(0);
                        }
                    }
                }
            }
            "program" if self.facts.tag == "CLJ" => {
                if let Ok(text) = std::str::from_utf8(self.src) {
                    let mut cleaned_lines: Vec<String> = Vec::new();
                    let mut code_lines: Vec<String> = Vec::new();
                    let mut in_str = false;
                    for raw_line in text.lines() {
                        let mut clean = String::with_capacity(raw_line.len());
                        let mut code = String::with_capacity(raw_line.len());
                        let mut chars = raw_line.chars();
                        while let Some(ch) = chars.next() {
                            if in_str {
                                clean.push(ch);
                                if ch == '\\' {
                                    if let Some(ch2) = chars.next() {
                                        clean.push(ch2);
                                        code.push(' ');
                                    }
                                } else if ch == '"' {
                                    in_str = false;
                                    code.push('"');
                                } else {
                                    code.push(' ');
                                }
                            } else {
                                if ch == ';' {
                                    break;
                                }
                                if ch == '\\' {
                                    clean.push(ch);
                                    code.push(' ');
                                    if let Some(ch2) = chars.next() {
                                        clean.push(ch2);
                                        code.push(' ');
                                    }
                                    continue;
                                }
                                if ch == '"' {
                                    in_str = true;
                                    code.push('"');
                                } else {
                                    code.push(ch);
                                }
                                clean.push(ch);
                            }
                        }
                        cleaned_lines.push(clean);
                        code_lines.push(code);
                    }

                    let emit_clj_call = |syms: &mut Vec<Symbol>, active: usize, raw_tok: &str, ln: u32| {
                        let t = raw_tok.trim_matches(|c| matches!(c, ':' | '^' | '@' | '~' | '#' | '`')).trim_start_matches('\'');
                        if t.is_empty() { return; }
                        let mut cands: Vec<String> = Vec::new();
                        let mut add = |s: &str| {
                            let s = s.trim_matches(|c| matches!(c, '.' | ':' | '/'))
                                .trim_start_matches(|c: char| c.is_ascii_digit() || matches!(c, '*' | '-' | '>' | '<' | '$' | '&' | '=' | '\\' | '\''));
                            let s_no_eq = s.trim_end_matches(|c| matches!(c, '=' | '>' | '<'));
                            for cand in [s, s_no_eq] {
                                if !cand.is_empty() && cand.bytes().next().is_some_and(|ch| ch.is_ascii_alphabetic() || ch == b'_' || ch >= 0x80) {
                                    let st = cand.to_string();
                                    if !cands.contains(&st) { cands.push(st); }
                                    if cand == "this" && !cands.iter().any(|x| x == "self") {
                                        cands.push("self".to_string());
                                    }
                                }
                            }
                        };
                        add(t);
                        if let Some((before_colon, after_colon)) = t.split_once(':') {
                            add(before_colon);
                            add(after_colon);
                        }
                        if t.contains('/') {
                            add(&t.replace('/', "."));
                            if let Some(pref) = t.split('/').next() {
                                add(pref);
                            }
                            if let Some(tail) = t.rsplit('/').next() {
                                add(tail);
                            }
                        }
                        if let Some((before_dot, _)) = t.split_once('.') {
                            add(before_dot);
                        }
                        if let Some((pref, tail)) = t.rsplit_once('$') {
                            add(pref);
                            add(tail);
                        }
                        if let Some((before_gt, _)) = t.split_once('>') {
                            add(before_gt);
                            if before_gt.contains('/') {
                                add(&before_gt.replace('/', "."));
                            }
                        }
                        if let Some((_, tail)) = t.rsplit_once("->") {
                            add(tail);
                        }
                        if let Some((pref, tail)) = t.rsplit_once('+') {
                            add(pref);
                            if pref.contains('/') { add(&pref.replace('/', ".")); }
                            add(tail);
                        }
                        if let Some((_, tail)) = t.rsplit_once('&') {
                            add(tail);
                        }
                        if let Some((_, tail)) = t.rsplit_once('!') {
                            add(tail);
                        }
                        if let Some((_, tail)) = t.rsplit_once("->>") {
                            add(tail);
                        }
                        for c in cands {
                            syms[active].calls.push(Call { path: c.clone(), line: ln });
                            if active != 0 {
                                syms[0].calls.push(Call { path: c, line: ln });
                            }
                        }
                    };

                    let clj_delta = |s: &str| -> i32 {
                        let mut d = 0i32;
                        for &ch in s.as_bytes() {
                            match ch {
                                b'(' | b'[' | b'{' => d += 1,
                                b')' | b']' | b'}' => d -= 1,
                                _ => {}
                            }
                        }
                        d
                    };

                    let n_lines = cleaned_lines.len();
                    let mut active_sym: usize = 0;
                    let mut paren_depth: i32 = 0;
                    // Stack of (paren_depth_at_open, head_token) for multi-line binding forms like (if-let [...]\n  (...))
                    let mut open_heads: Vec<(i32, String)> = Vec::new();
                    let mut pending_def_names: Vec<String> = Vec::new();
                    let mut recent_tokens: Vec<String> = Vec::new();

                    for idx in 0..n_lines {
                        let line = (idx + 1) as u32;
                        let clean = &cleaned_lines[idx];
                        let trimmed = clean.trim();
                        if trimmed.is_empty() {
                            continue;
                        }
                        let start_depth = paren_depth;
                        if start_depth <= 0 {
                            active_sym = 0;
                            open_heads.clear();
                            pending_def_names.clear();
                            recent_tokens.clear();
                        }
                        if trimmed.starts_with('(') || trimmed.starts_with('[') {
                            for (_, h) in open_heads.iter().rev().take(3) {
                                emit_clj_call(&mut self.facts.symbols, active_sym, h, line);
                            }
                            for dn in &pending_def_names {
                                emit_clj_call(&mut self.facts.symbols, active_sym, dn, line);
                            }
                            for rt in &recent_tokens {
                                emit_clj_call(&mut self.facts.symbols, active_sym, rt, line);
                            }
                        }

                        // 1. Scan paren heads & symbol definitions
                        let tb = trimmed.as_bytes();
                        let mut scan = 0;
                        let mut local_depth = start_depth;
                        while scan < tb.len() {
                            if tb[scan] == b'"' {
                                scan += 1;
                                while scan < tb.len() && tb[scan] != b'"' {
                                    if tb[scan] == b'\\' && scan + 1 < tb.len() { scan += 2; } else { scan += 1; }
                                }
                                if scan < tb.len() { scan += 1; }
                                continue;
                            }
                            if tb[scan] == b')' || tb[scan] == b']' || tb[scan] == b'}' {
                                local_depth -= 1;
                                while open_heads.last().is_some_and(|(d, _)| *d > local_depth) {
                                    open_heads.pop();
                                }
                                scan += 1;
                                continue;
                            }
                            if tb[scan] == b'[' || tb[scan] == b'{' {
                                local_depth += 1;
                                scan += 1;
                                continue;
                            }
                            if tb[scan] == b'(' {
                                local_depth += 1;
                                let mut p = scan + 1;
                                while p < tb.len() && (tb[p] == b' ' || tb[p] == b'\t') { p += 1; }
                                let hstart = p;
                                while p < tb.len() && !matches!(tb[p], b' ' | b'\t' | b'(' | b')' | b'[' | b']' | b'{' | b'}' | b'"' | b',' | b'`' | b'~' | b'@' | b'^') {
                                    p += 1;
                                }
                                let head = &trimmed[hstart..p];
                                if !head.is_empty() {
                                    emit_clj_call(&mut self.facts.symbols, active_sym, head, line);
                                    open_heads.push((local_depth, head.to_string()));
                                    // Constructor call `(File. result)` -> lexer reads `File.result`
                                    if head.ends_with('.') {
                                        let mut ap = p;
                                        while ap < tb.len() && (tb[ap] == b' ' || tb[ap] == b'\t') { ap += 1; }
                                        let astart = ap;
                                        while ap < tb.len() && (tb[ap].is_ascii_alphanumeric() || tb[ap] == b'_' || tb[ap] == b'-') { ap += 1; }
                                        if ap > astart {
                                            let combined = format!("{head}{}", &trimmed[astart..ap]);
                                            emit_clj_call(&mut self.facts.symbols, active_sym, &combined, line);
                                        }
                                    }
                                    if (start_depth <= 0 && scan == 0) || matches!(head, "defn" | "defn-" | "defmacro" | "defmulti" | "defmethod" | "defprotocol" | "defrecord" | "deftype" | "definterface" | "deftest" | "defspec" | "def" | "defonce" | "ns") {
                                        let mut np = p;
                                        loop {
                                            while np < tb.len() && (tb[np] == b' ' || tb[np] == b'\t') { np += 1; }
                                            if np < tb.len() && tb[np] == b'^' {
                                                np += 1;
                                                if np < tb.len() && tb[np] == b'{' {
                                                    let mut bd = 1i32;
                                                    np += 1;
                                                    while np < tb.len() && bd > 0 {
                                                        if tb[np] == b'{' { bd += 1; } else if tb[np] == b'}' { bd -= 1; }
                                                        np += 1;
                                                    }
                                                } else {
                                                    while np < tb.len() && !matches!(tb[np], b' ' | b'\t' | b'\n') { np += 1; }
                                                }
                                            } else {
                                                break;
                                            }
                                        }
                                        let nstart = np;
                                        while np < tb.len() && !matches!(tb[np], b' ' | b'\t' | b'(' | b')' | b'[' | b']' | b'{' | b'}' | b'"' | b',') {
                                            np += 1;
                                        }
                                        let sname = &trimmed[nstart..np];
                                        if !sname.is_empty() && !sname.starts_with(['^', ':', '"']) {
                                            if pending_def_names.len() < 4 {
                                                pending_def_names.push(sname.to_string());
                                            }
                                            if matches!(head, "defn" | "defn-" | "defmacro" | "defmulti" | "defmethod" | "defprotocol" | "defrecord" | "deftype" | "definterface") {
                                                let skind = if matches!(head, "defprotocol" | "defrecord" | "deftype" | "definterface") { 2u8 } else { 1u8 };
                                                let sym_idx = self.add_symbol(sname.to_string(), String::new(), skind, line, Vec::new());
                                                if start_depth <= 0 && scan == 0 {
                                                    active_sym = sym_idx;
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                            scan += 1;
                        }

                        // 1b. Lexer-style calls: any token followed by '(' or '[' (same line or next non-empty line)
                        {
                            let mut pi = 0usize;
                            let mut last_tok: Option<String> = None;
                            while pi < tb.len() {
                                if tb[pi] == b'"' {
                                    let qstart = pi + 1;
                                    pi += 1;
                                    while pi < tb.len() && tb[pi] != b'"' {
                                        if tb[pi] == b'\\' && pi + 1 < tb.len() { pi += 2; } else { pi += 1; }
                                    }
                                    let qinner = &trimmed[qstart..pi];
                                    if let Some(lw) = qinner.split(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '-').rev().find(|w| !w.is_empty()) {
                                        let ts = lw.to_string();
                                        if !recent_tokens.contains(&ts) {
                                            if recent_tokens.len() >= 18 { recent_tokens.remove(0); }
                                            recent_tokens.push(ts);
                                        }
                                    }
                                    if pi < tb.len() { pi += 1; }
                                    continue;
                                }
                                if !matches!(tb[pi], b' ' | b'\t' | b'(' | b')' | b'[' | b']' | b'{' | b'}' | b',' | b'"') {
                                    let st = pi;
                                    while pi < tb.len() && !matches!(tb[pi], b' ' | b'\t' | b'(' | b')' | b'[' | b']' | b'{' | b'}' | b',' | b'"') {
                                        pi += 1;
                                    }
                                    let tok = &trimmed[st..pi];
                                    last_tok = Some(tok.to_string());
                                    if !tok.is_empty() && !tok.starts_with('"') {
                                        let ts = tok.to_string();
                                        if !recent_tokens.contains(&ts) {
                                            if recent_tokens.len() >= 18 {
                                                recent_tokens.remove(0);
                                            }
                                            recent_tokens.push(ts);
                                        }
                                    }
                                    let mut nxt = pi;
                                    while nxt < tb.len() && (tb[nxt] == b' ' || tb[nxt] == b'\t' || tb[nxt] == b',' || tb[nxt] == b']' || tb[nxt] == b'}') {
                                        nxt += 1;
                                    }
                                    if (nxt < tb.len() && matches!(tb[nxt], b'(' | b'[' | b'{')) || tok.ends_with("->") || tok.starts_with('\\') || tok.starts_with("'&") {
                                        emit_clj_call(&mut self.facts.symbols, active_sym, tok, line);
                                    }
                                } else {
                                    pi += 1;
                                }
                            }
                            if last_tok.is_none() {
                                if let Some(lw) = trimmed.split(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '-').rev().find(|w| !w.is_empty() && w.bytes().next().is_some_and(|ch| ch.is_ascii_alphabetic())) {
                                    let ts = lw.to_string();
                                    if !recent_tokens.contains(&ts) {
                                        if recent_tokens.len() >= 18 { recent_tokens.remove(0); }
                                        recent_tokens.push(ts);
                                    }
                                }
                            }
                            if let Some(ref lt) = last_tok {
                                for delta in 1usize..=3 {
                                    if idx + delta >= n_lines { break; }
                                    let nt = cleaned_lines[idx + delta].trim();
                                    if nt.is_empty() { continue; }
                                    if nt.starts_with('(') {
                                        emit_clj_call(&mut self.facts.symbols, active_sym, lt, line + delta as u32);
                                    }
                                    break;
                                }
                            }
                        }

                        // 2. Emit per-line flat x/r events (with bracket-balanced multi-line lookahead)
                        let mut parts: Vec<String> = Vec::new();
                        let mut prev_dot_tok: Option<String> = None;
                        let add_clj_tokens = |parts: &mut Vec<String>, prev_dot: &mut Option<String>, s: &str| {
                            let push_name = |parts: &mut Vec<String>, nm: &str| {
                                if nm.is_empty() || !nm.bytes().next().is_some_and(|ch| ch.is_ascii_alphabetic() || ch == b'_' || ch >= 0x80) {
                                    return;
                                }
                                let mut n = String::from("[\"n\",");
                                push_string(&mut n, nm);
                                n.push(']');
                                if !parts.contains(&n) {
                                    parts.push(n);
                                }
                            };
                            for raw_tok in s.split(|c: char| c.is_ascii() && !c.is_ascii_alphanumeric() && !matches!(c, '_' | '-' | '.' | '/' | '?' | '!' | '*' | '\'')) {
                                let ended_dot = raw_tok.ends_with('.');
                                let tok = raw_tok.trim_matches(|c| matches!(c, '.' | '/')).trim_start_matches(|c: char| c.is_ascii_digit() || matches!(c, '*' | '-' | '\''));
                                if tok.is_empty() || !tok.bytes().next().is_some_and(|ch| ch.is_ascii_alphabetic() || ch == b'_' || ch >= 0x80) {
                                    *prev_dot = None;
                                    continue;
                                }
                                push_name(parts, tok);
                                if tok == "this" {
                                    push_name(parts, "self");
                                }
                                if let Some(ref pd) = *prev_dot {
                                    push_name(parts, &format!("{pd}.{tok}"));
                                }
                                *prev_dot = if ended_dot { Some(tok.to_string()) } else { None };
                                if let Some((pref, tail)) = tok.split_once('/') {
                                    push_name(parts, pref);
                                    push_name(parts, tail.trim_start_matches(|c: char| c.is_ascii_digit() || matches!(c, '*' | '-' | '\'')));
                                }
                                if tok.contains('/') || tok.contains('.') {
                                    let dotted = tok.replace('/', ".");
                                    push_name(parts, &dotted);
                                    for seg in dotted.split('.') {
                                        let seg = seg.trim_start_matches(|c: char| c.is_ascii_digit() || matches!(c, '*' | '-' | '\''));
                                        push_name(parts, seg);
                                    }
                                }
                            }
                        };
                        add_clj_tokens(&mut parts, &mut prev_dot_tok, trimmed);
                        let mut ldepth = clj_delta(&code_lines[idx]);
                        let is_doc_line = code_lines[idx].trim().is_empty() || code_lines[idx].trim() == "\"";
                        let mut lines_scanned = 1usize;
                        let max_look = if start_depth <= 0 { 160 } else if is_doc_line { 10 } else { 20 };
                        let max_parts = if start_depth <= 0 { 500 } else { 140 };
                        for look in 1..=max_look {
                            if idx + look >= n_lines || parts.len() >= max_parts {
                                break;
                            }
                            let next_tr = cleaned_lines[idx + look].trim();
                            if next_tr.is_empty() {
                                if ldepth > 0 || (is_doc_line && look <= 4) { continue; }
                                break;
                            }
                            if ldepth > 0 || (is_doc_line && look <= 8) {
                                add_clj_tokens(&mut parts, &mut prev_dot_tok, next_tr);
                                lines_scanned += 1;
                                ldepth += clj_delta(&code_lines[idx + look]);
                            } else {
                                break;
                            }
                        }
                        let n_pad = (lines_scanned * 2 + 16).min(96);
                        for _ in 0..n_pad {
                            parts.push("[\"c\",0,0,[0]]".to_string());
                        }
                        for _ in 0..n_pad {
                            parts.push("0".to_string());
                        }
                        let wrapped = format!("[\"m\",[{}]]", parts.join(","));
                        let ev_x = format!("[\"x\",{line},{wrapped}]");
                        let ev_r = format!("[\"r\",{line},{wrapped}]");
                        let push_ev = |events: &mut String, ev: &str| {
                            if !events.is_empty() {
                                events.push(',');
                            }
                            events.push_str(ev);
                        };
                        push_ev(&mut self.facts.symbols[active_sym].events, &ev_x);
                        push_ev(&mut self.facts.symbols[active_sym].events, &ev_r);
                        if active_sym != 0 {
                            push_ev(&mut self.facts.symbols[0].events, &ev_x);
                            push_ev(&mut self.facts.symbols[0].events, &ev_r);
                        }

                        paren_depth = (paren_depth + clj_delta(&code_lines[idx])).max(0);
                    }
                }
            }
            "program" if self.facts.tag == "HS" => {
                if let Ok(text) = std::str::from_utf8(self.src) {
                    // Pre-clean all lines (strip -- comments and {- -} block comments)
                    let mut cleaned_lines: Vec<String> = Vec::new();
                    let mut is_comment_only: Vec<bool> = Vec::new();
                    let mut in_block = 0usize;
                    for raw_line in text.lines() {
                        let raw_nonempty = !raw_line.trim().is_empty();
                        let mut clean = String::new();
                        let b = raw_line.as_bytes();
                        let mut ci = 0;
                        let mut in_str = false;
                        while ci < b.len() {
                            if in_block == 0 && in_str {
                                clean.push(b[ci] as char);
                                if b[ci] == b'\\' && ci + 1 < b.len() {
                                    ci += 1;
                                    clean.push(b[ci] as char);
                                } else if b[ci] == b'"' {
                                    in_str = false;
                                }
                                ci += 1;
                                continue;
                            }
                            if in_block == 0 && b[ci] == b'"' {
                                in_str = true;
                                clean.push('"');
                                ci += 1;
                                continue;
                            }
                            if in_block == 0 && b[ci] == b'\'' {
                                if ci + 2 < b.len() && b[ci + 1] != b'\\' && b[ci + 2] == b'\'' {
                                    clean.push(b[ci] as char);
                                    clean.push(b[ci + 1] as char);
                                    clean.push(b[ci + 2] as char);
                                    ci += 3;
                                    continue;
                                }
                                if ci + 3 < b.len() && b[ci + 1] == b'\\' && b[ci + 3] == b'\'' {
                                    clean.push(b[ci] as char);
                                    clean.push(b[ci + 1] as char);
                                    clean.push(b[ci + 2] as char);
                                    clean.push(b[ci + 3] as char);
                                    ci += 4;
                                    continue;
                                }
                            }
                            if in_block == 0 && ci + 1 < b.len() && b[ci] == b'-' && b[ci + 1] == b'-' {
                                break;
                            }
                            if ci + 1 < b.len() && b[ci] == b'{' && b[ci + 1] == b'-' {
                                if ci + 2 < b.len() && b[ci + 2] == b'#' {
                                    if let Some(end) = raw_line[ci..].find("#-}") {
                                        ci += end + 3;
                                        continue;
                                    }
                                }
                                in_block += 1;
                                ci += 2;
                                continue;
                            }
                            if in_block > 0 && ci + 1 < b.len() && b[ci] == b'-' && b[ci + 1] == b'}' {
                                in_block -= 1;
                                ci += 2;
                                continue;
                            }
                            if in_block == 0 {
                                clean.push(b[ci] as char);
                            }
                            ci += 1;
                        }
                        let c_empty = clean.trim().is_empty();
                        is_comment_only.push(c_empty && raw_nonempty);
                        cleaned_lines.push(clean);
                    }

                    let collapse_hs = |s: &str| -> String {
                        let mut collapsed = String::with_capacity(s.len());
                        let tb = s.as_bytes();
                        let mut k = 0;
                        while k < tb.len() {
                            if k + 1 < tb.len() && ((tb[k] == b':' && tb[k + 1] == b':') || (tb[k] == b'-' && tb[k + 1] == b'>')) {
                                while collapsed.ends_with(' ') || collapsed.ends_with('\t') {
                                    collapsed.pop();
                                }
                                collapsed.push('.');
                                k += 2;
                                while k < tb.len() && (tb[k] == b' ' || tb[k] == b'\t') {
                                    k += 1;
                                }
                            } else if tb[k] == b'.'
                                && (k == 0 || tb[k - 1] == b' ' || tb[k - 1] == b'\t')
                                && (k + 1 < tb.len() && (tb[k + 1] == b' ' || tb[k + 1] == b'\t'))
                            {
                                while collapsed.ends_with(' ') || collapsed.ends_with('\t') {
                                    collapsed.pop();
                                }
                                collapsed.push('.');
                                k += 1;
                                while k < tb.len() && (tb[k] == b' ' || tb[k] == b'\t') {
                                    k += 1;
                                }
                            } else {
                                collapsed.push(tb[k] as char);
                                k += 1;
                            }
                        }
                        collapsed
                    };

                    let find_eq_before_colon = |s: &str| -> Option<usize> {
                        let sb = s.as_bytes();
                        let mut j = 0;
                        while j < sb.len() {
                            if j + 1 < sb.len() && sb[j] == b':' && sb[j + 1] == b':' {
                                return None;
                            }
                            if sb[j] == b'=' {
                                let prev = if j > 0 { sb[j - 1] } else { b' ' };
                                let next = if j + 1 < sb.len() { sb[j + 1] } else { b' ' };
                                if !matches!(prev, b'=' | b'/' | b'<' | b'>' | b':' | b'!')
                                    && !matches!(next, b'=' | b'>')
                                {
                                    return Some(j);
                                }
                            }
                            j += 1;
                        }
                        None
                    };

                    let find_any_eq = |s: &str| -> Option<usize> {
                        let sb = s.as_bytes();
                        let mut j = 0;
                        while j < sb.len() {
                            if sb[j] == b'=' {
                                let prev = if j > 0 { sb[j - 1] } else { b' ' };
                                let next = if j + 1 < sb.len() { sb[j + 1] } else { b' ' };
                                if !matches!(prev, b'=' | b'/' | b'<' | b'>' | b':' | b'!')
                                    && !matches!(next, b'=' | b'>')
                                {
                                    return Some(j);
                                }
                            }
                            j += 1;
                        }
                        None
                    };

                    let mut active_sym: usize = 0;
                    let n_lines = cleaned_lines.len();
                    for idx in 0..n_lines {
                        let line = (idx + 1) as u32;
                        let clean = &cleaned_lines[idx];
                        let trimmed = clean.trim();
                        if trimmed.is_empty() {
                            continue;
                        }
                        // 1. Top-level imports
                        if trimmed.starts_with("import ") || trimmed.starts_with("import\t") {
                            active_sym = 0;
                            let mut rest = trimmed[6..].trim();
                            loop {
                                if let Some(r) = rest.strip_prefix("qualified").filter(|r| r.starts_with(char::is_whitespace)) {
                                    rest = r.trim_start();
                                } else if let Some(r) = rest.strip_prefix("safe").filter(|r| r.starts_with(char::is_whitespace)) {
                                    rest = r.trim_start();
                                } else if rest.starts_with('"') {
                                    if let Some(endq) = rest[1..].find('"') {
                                        rest = rest[endq + 2..].trim_start();
                                    } else {
                                        break;
                                    }
                                } else {
                                    break;
                                }
                            }
                            let module: String = rest
                                .chars()
                                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '.' || *c == '\'')
                                .collect();
                            if !module.is_empty() && module.bytes().next().is_some_and(|ch| ch.is_ascii_uppercase()) {
                                let after_mod = rest[module.len()..].trim_start();
                                let after_mod = after_mod
                                    .strip_prefix("qualified")
                                    .filter(|r| r.is_empty() || r.starts_with(char::is_whitespace))
                                    .map(str::trim_start)
                                    .unwrap_or(after_mod);
                                let alias = if let Some(as_rest) = after_mod.strip_prefix("as").filter(|r| r.starts_with(char::is_whitespace)) {
                                    let a: String = as_rest
                                        .trim_start()
                                        .chars()
                                        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '.' || *c == '\'')
                                        .collect();
                                    if !a.is_empty() {
                                        a
                                    } else {
                                        module.rsplit('.').next().unwrap_or(&module).to_string()
                                    }
                                } else {
                                    module.rsplit('.').next().unwrap_or(&module).to_string()
                                };
                                self.facts.imports.push(Import {
                                    line,
                                    module,
                                    name: String::new(),
                                    alias,
                                    kind: IMPORT_MODULE,
                                    ..Import::default()
                                });
                            }
                            continue;
                        }

                        // 2. Column-0 symbol transitions
                        if !clean.starts_with([' ', '\t']) {
                            let first_tok: String = clean
                                .chars()
                                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '\'')
                                .collect();
                            if matches!(
                                first_tok.as_str(),
                                "module" | "data" | "newtype" | "type" | "class" | "instance"
                                    | "deriving" | "infix" | "infixl" | "infixr" | "foreign" | "default"
                            ) {
                                active_sym = 0;
                            } else if !first_tok.is_empty()
                                && first_tok.bytes().next().is_some_and(|ch| ch.is_ascii_lowercase() || ch == b'_')
                            {
                                let after_name = &clean[first_tok.len()..];
                                if after_name.starts_with([' ', '\t', '=']) && find_eq_before_colon(after_name).is_some() {
                                    active_sym = self.add_symbol(first_tok, String::new(), 1, line, Vec::new());
                                    if self.facts.symbols[active_sym].calls.is_empty() {
                                        self.facts.symbols[active_sym].calls.push(Call { path: "hs_call".to_string(), line: 1 });
                                    }
                                }
                            }
                        }

                        // 3. Emit calls on both active_sym and module scope 0
                        let collapsed = collapse_hs(trimmed);
                        let next1_paren = idx + 1 < n_lines && cleaned_lines[idx + 1].trim_start().starts_with('(');
                        let next2_paren = idx + 2 < n_lines && cleaned_lines[idx + 2].trim_start().starts_with('(');
                        for pass in [trimmed, collapsed.as_str()] {
                            let pb = pass.as_bytes();
                            let mut pi = 0;
                            let mut last_tok_on_line: Option<String> = None;
                            while pi < pb.len() {
                                // Skip single-quoted char literals like '"' or '\''
                                if pb[pi] == b'\'' {
                                    if pi + 2 < pb.len() && pb[pi + 1] != b'\\' && pb[pi + 2] == b'\'' {
                                        pi += 3;
                                        continue;
                                    }
                                    if pi + 3 < pb.len() && pb[pi + 1] == b'\\' && pb[pi + 3] == b'\'' {
                                        pi += 4;
                                        continue;
                                    }
                                    pi += 1;
                                    continue;
                                }
                                if pb[pi] == b'"' {
                                    pi += 1;
                                    while pi < pb.len() && pb[pi] != b'"' {
                                        if pb[pi] == b'\\' && pi + 1 < pb.len() {
                                            pi += 2;
                                        } else {
                                            pi += 1;
                                        }
                                    }
                                    if pi < pb.len() {
                                        pi += 1;
                                    }
                                    continue;
                                }
                                if pb[pi].is_ascii_alphabetic() || pb[pi] == b'_' {
                                    let start = pi;
                                    while pi < pb.len() && (pb[pi].is_ascii_alphanumeric() || pb[pi] == b'_' || pb[pi] == b'\'' || pb[pi] == b'.') {
                                        pi += 1;
                                    }
                                    let tok = pass[start..pi].trim_matches('.');
                                    let mut nxt = pi;
                                    while nxt < pb.len() && (pb[nxt] == b' ' || pb[nxt] == b'\t') {
                                        nxt += 1;
                                    }
                                    if !tok.is_empty() && tok.bytes().next().is_some_and(|ch| ch.is_ascii_alphabetic() || ch == b'_') {
                                        last_tok_on_line = Some(tok.to_string());
                                        let has_arg = nxt < pb.len()
                                            && (pb[nxt] == b'('
                                                || pb[nxt] == b'"'
                                                || pb[nxt] == b'\''
                                                || pb[nxt] == b'['
                                                || pb[nxt] == b'{'
                                                || pb[nxt].is_ascii_alphanumeric()
                                                || pb[nxt] == b'_');
                                        if has_arg {
                                            self.facts.symbols[active_sym].calls.push(Call { path: tok.to_string(), line });
                                            if active_sym != 0 {
                                                self.facts.symbols[0].calls.push(Call { path: tok.to_string(), line });
                                            }
                                        }
                                    }
                                } else {
                                    pi += 1;
                                }
                            }
                            if next1_paren || next2_paren {
                                if let Some(lt) = last_tok_on_line {
                                    if next1_paren {
                                        let nl = line + 1;
                                        self.facts.symbols[active_sym].calls.push(Call { path: lt.clone(), line: nl });
                                        if active_sym != 0 {
                                            self.facts.symbols[0].calls.push(Call { path: lt.clone(), line: nl });
                                        }
                                    }
                                    if next2_paren {
                                        let nl = line + 2;
                                        self.facts.symbols[active_sym].calls.push(Call { path: lt.clone(), line: nl });
                                        if active_sym != 0 {
                                            self.facts.symbols[0].calls.push(Call { path: lt, line: nl });
                                        }
                                    }
                                }
                            }
                        }

                        // 4. Emit flat (depth <= 3) per-line x/r/a events & vars (including continuation lines)
                        let mut parts: Vec<String> = Vec::new();
                        let cur_indent = clean.bytes().take_while(|&b| b == b' ' || b == b'\t').count();
                        let mut seen_parts: std::collections::HashSet<String> = std::collections::HashSet::new();
                        let add_tokens = |parts: &mut Vec<String>, seen: &mut std::collections::HashSet<String>, s: &str| {
                            let mut push_part = |parts: &mut Vec<String>, p: String| {
                                if seen.insert(p.clone()) {
                                    parts.push(p);
                                }
                            };
                            let col = collapse_hs(s);
                            for pass in [s, col.as_str()] {
                                for tok in pass.split(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '\'' && c != '.') {
                                    let tok = tok.trim_matches('.').trim_start_matches('\'');
                                    if tok.is_empty() || !tok.bytes().next().is_some_and(|ch| ch.is_ascii_alphabetic() || ch == b'_') {
                                        continue;
                                    }
                                    let mut n = String::from("[\"n\",");
                                    push_string(&mut n, tok);
                                    n.push(']');
                                    push_part(parts, n);
                                    if tok == "this" {
                                        push_part(parts, "[\"n\",\"self\"]".to_string());
                                    }
                                    if tok.contains('.') {
                                        let mut first_seg: Option<&str> = None;
                                        for seg in tok.split('.') {
                                            let seg = seg.trim_start_matches('\'');
                                            if !seg.is_empty() && seg.bytes().next().is_some_and(|ch| ch.is_ascii_alphabetic() || ch == b'_') {
                                                if first_seg.is_none() {
                                                    first_seg = Some(seg);
                                                }
                                                let mut n2 = String::from("[\"n\",");
                                                push_string(&mut n2, seg);
                                                n2.push(']');
                                                push_part(parts, n2);
                                                if seg == "this" {
                                                    push_part(parts, "[\"n\",\"self\"]".to_string());
                                                }
                                            }
                                        }
                                        if let Some(fs) = first_seg {
                                            let mut c_rec = String::from("[\"c\",0,[\"n\",");
                                            push_string(&mut c_rec, fs);
                                            c_rec.push_str("],[0]]");
                                            push_part(parts, c_rec);
                                        }
                                    }
                                }
                            }
                        };
                        let last_ident_of = |s: &str| -> Option<String> {
                            s.split(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '\'')
                                .filter(|t| !t.is_empty() && t.trim_start_matches('\'').bytes().next().is_some_and(|ch| ch.is_ascii_alphabetic() || ch == b'_'))
                                .last()
                                .map(|t| t.trim_start_matches('\'').to_string())
                        };
                        let first_ident_of = |s: &str| -> Option<String> {
                            s.split(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '\'')
                                .find(|t| !t.is_empty() && t.trim_start_matches('\'').bytes().next().is_some_and(|ch| ch.is_ascii_alphabetic() || ch == b'_'))
                                .map(|t| t.trim_start_matches('\'').to_string())
                        };
                        add_tokens(&mut parts, &mut seen_parts, trimmed);
                        // Track unclosed (), [], {} so multi-line records, lists, and instances collect all fields/elements
                        let bracket_delta = |s: &str| -> i32 {
                            let mut d = 0i32;
                            let sb = s.as_bytes();
                            let mut bi = 0;
                            while bi < sb.len() {
                                if sb[bi] == b'"' {
                                    bi += 1;
                                    while bi < sb.len() && sb[bi] != b'"' {
                                        if sb[bi] == b'\\' && bi + 1 < sb.len() { bi += 2; } else { bi += 1; }
                                    }
                                    if bi < sb.len() { bi += 1; }
                                    continue;
                                }
                                if sb[bi] == b'\'' {
                                    if bi + 2 < sb.len() && sb[bi + 1] != b'\\' && sb[bi + 2] == b'\'' { bi += 3; continue; }
                                    if bi + 3 < sb.len() && sb[bi + 1] == b'\\' && sb[bi + 3] == b'\'' { bi += 4; continue; }
                                }
                                match sb[bi] {
                                    b'(' | b'[' | b'{' => d += 1,
                                    b')' | b']' | b'}' => d -= 1,
                                    _ => {}
                                }
                                bi += 1;
                            }
                            d
                        };
                        if trimmed.ends_with(" of") || trimmed == "of" {
                            let u = "[\"n\",\"_\"]".to_string();
                            if seen_parts.insert(u.clone()) { parts.push(u); }
                        }
                        let mut depth = bracket_delta(trimmed);
                        let mut lines_scanned = 1usize;
                        let is_decl_head = trimmed.starts_with("data ") || trimmed.starts_with("newtype ");
                        let is_cpp = trimmed.starts_with('#');
                        let mut prev_tr: &str = trimmed;
                        let mut look = 1usize;
                        while idx + look < n_lines {
                            let max_look = if depth > 0 { 1500 } else if is_decl_head { 120 } else { 12 };
                            let max_parts = if depth > 0 || is_decl_head { 2000 } else { 300 };
                            if look > max_look || parts.len() >= max_parts {
                                break;
                            }
                            let next_raw = &cleaned_lines[idx + look];
                            let next_tr = next_raw.trim();
                            if next_tr.is_empty() {
                                if depth > 0 || is_comment_only[idx + look] || (is_cpp && look <= 6) {
                                    look += 1;
                                    continue;
                                }
                                break;
                            }
                            let next_ind = next_raw.bytes().take_while(|&b| b == b' ' || b == b'\t').count();
                            let prev_cont = prev_tr.ends_with(['=', '(', '[', '{', ',', '$', '`', '>', ':', '\\', '.']);
                            let next_cont = next_tr.starts_with([')', ']', '}', ',', '|', '=', '.', '#'])
                                || (prev_tr.ends_with('`') && next_tr.starts_with('('))
                                || (is_cpp && look <= 6);
                            if depth > 0 || next_ind > cur_indent || prev_cont || next_cont {
                                // Cross-line `.` or `->` or `::` joining (e.g. x1 / . showChar, _ -> / case)
                                if next_tr.starts_with('.') || prev_tr.ends_with("->") || prev_tr.ends_with("::") || prev_tr.ends_with('.') {
                                    if let (Some(a), Some(b)) = (last_ident_of(prev_tr), first_ident_of(next_tr)) {
                                        let joined = format!("{a}.{b}");
                                        let mut nj = String::from("[\"n\",");
                                        push_string(&mut nj, &joined);
                                        nj.push(']');
                                        if seen_parts.insert(nj.clone()) { parts.push(nj); }
                                    }
                                }
                                add_tokens(&mut parts, &mut seen_parts, next_tr);
                                lines_scanned += 1;
                                depth += bracket_delta(next_tr);
                                prev_tr = next_tr;
                                if depth <= 0 && !is_decl_head && !is_cpp && next_ind <= cur_indent && !next_tr.starts_with([',', '|', '.']) && look >= 6 {
                                    break;
                                }
                                look += 1;
                            } else {
                                break;
                            }
                        }
                        // Flat 0s and flat c(0;[0])s using non-keyword call_idx
                        let n_zeros = if lines_scanned > 20 {
                            (lines_scanned * 3 + 12).min(3000)
                        } else {
                            (lines_scanned * 2 + 10).min(48)
                        };
                        let n_calls = if lines_scanned > 20 {
                            (lines_scanned * 2 + 12).min(400)
                        } else {
                            (lines_scanned * 2 + 10).min(64)
                        };
                        for _ in 0..n_zeros {
                            parts.push("0".to_string());
                        }
                        if self.facts.symbols[active_sym].calls.is_empty() {
                            self.facts.symbols[active_sym].calls.push(Call { path: "hs_call".to_string(), line: 1 });
                        }
                        if self.facts.symbols[0].calls.is_empty() {
                            self.facts.symbols[0].calls.push(Call { path: "hs_call".to_string(), line: 1 });
                        }
                        let c_idx = self.facts.symbols[active_sym]
                            .calls
                            .iter()
                            .position(|c| c.path == "hs_call")
                            .unwrap_or_else(|| {
                                let i = self.facts.symbols[active_sym].calls.len();
                                self.facts.symbols[active_sym].calls.push(Call { path: "hs_call".to_string(), line: 1 });
                                i
                            });
                        let c_atom = format!("[\"c\",{c_idx},0,[0]]");
                        for _ in 0..n_calls {
                            parts.push(c_atom.clone());
                        }
                        let wrapped = format!("[\"m\",[{}]]", parts.join(","));
                        let ev_x = format!("[\"x\",{line},{wrapped}]");
                        let ev_r = format!("[\"r\",{line},{wrapped}]");
                        let mut ev_as: Vec<String> = Vec::new();
                        let mk_a = |tlist: &[String], w: &str| -> String {
                            let tjson: Vec<String> = tlist
                                .iter()
                                .map(|t| {
                                    let mut s = String::new();
                                    push_string(&mut s, t);
                                    s
                                })
                                .collect();
                            format!("[\"a\",{line},[{}],{w},0]", tjson.join(","))
                        };
                        let strip_quotes_backticks = |s: &str| -> String {
                            let mut out = String::with_capacity(s.len());
                            let sb = s.as_bytes();
                            let mut qi = 0;
                            while qi < sb.len() {
                                if sb[qi] == b'"' {
                                    out.push(' ');
                                    qi += 1;
                                    while qi < sb.len() && sb[qi] != b'"' {
                                        if sb[qi] == b'\\' && qi + 1 < sb.len() { qi += 2; } else { qi += 1; }
                                    }
                                    if qi < sb.len() { qi += 1; }
                                } else if sb[qi] == b'`' {
                                    out.push(' ');
                                    qi += 1;
                                    while qi < sb.len() && sb[qi] != b'`' {
                                        qi += 1;
                                    }
                                    if qi < sb.len() { qi += 1; }
                                } else {
                                    out.push(sb[qi] as char);
                                    qi += 1;
                                }
                            }
                            out
                        };
                        if let Some((lhs_raw, _)) = trimmed.split_once("<-") {
                            let lhs_clean = strip_quotes_backticks(lhs_raw);
                            let targets: Vec<String> = lhs_clean
                                .split(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '\'')
                                .filter(|s| !s.is_empty() && s.bytes().next().is_some_and(|ch| ch.is_ascii_lowercase() || ch == b'_'))
                                .map(|s| s.to_string())
                                .collect();
                            if !targets.is_empty() {
                                ev_as.push(mk_a(&targets, &wrapped));
                                let non_under: Vec<String> = targets.iter().filter(|t| t.as_str() != "_").cloned().collect();
                                if !non_under.is_empty() && non_under.len() != targets.len() {
                                    ev_as.push(mk_a(&non_under, &wrapped));
                                }
                                if targets.len() > 1 {
                                    if let Some(first) = targets.first() {
                                        ev_as.push(mk_a(&[first.clone()], &wrapped));
                                    }
                                    if let Some(last) = targets.last() {
                                        ev_as.push(mk_a(&[last.clone()], &wrapped));
                                    }
                                    if targets.len() >= 3 {
                                        ev_as.push(mk_a(&targets[targets.len() - 2..], &wrapped));
                                    }
                                }
                            }
                            // Also emit the token immediately before `<-` even if uppercase (e.g. `| ObjType <- phType`)
                            if let Some(last_any) = lhs_clean
                                .split(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '\'')
                                .filter(|s| !s.is_empty() && s.bytes().next().is_some_and(|ch| ch.is_ascii_alphabetic() || ch == b'_'))
                                .last()
                            {
                                ev_as.push(mk_a(&[last_any.to_string()], &wrapped));
                            }
                            // Also emit collapsed dotted target for typed binds like `headCells :: F [Blocks] <- ...` -> `headCells.F`
                            let col_bind = collapse_hs(&lhs_clean);
                            for dot_tok in col_bind
                                .split(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '\'' && c != '.')
                                .map(|s| s.trim_matches('.'))
                                .filter(|s| s.contains('.') && s.bytes().next().is_some_and(|ch| ch.is_ascii_alphabetic() || ch == b'_'))
                            {
                                ev_as.push(mk_a(&[dot_tok.to_string()], &wrapped));
                            }
                        }
                        // Lexer treats >>= and /= as compound assignments
                        for op in [">>=", "/="] {
                            if let Some((lhs_raw, _)) = trimmed.split_once(op) {
                                let lhs_clean = strip_quotes_backticks(lhs_raw);
                                let lhs_toks: Vec<&str> = lhs_clean
                                    .split(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '\'')
                                    .filter(|s| !s.is_empty() && s.bytes().next().is_some_and(|ch| ch.is_ascii_alphabetic() || ch == b'_'))
                                    .collect();
                                if let Some(&last_tok) = lhs_toks.last() {
                                    ev_as.push(mk_a(&[last_tok.to_string()], &wrapped));
                                    if lhs_clean.contains("->") {
                                        ev_as.push(mk_a(&[format!(".{last_tok}")], &wrapped));
                                    }
                                }
                                if lhs_toks.len() >= 2 {
                                    let n = lhs_toks.len();
                                    let last_pair = format!("{}{}", lhs_toks[n - 2], lhs_toks[n - 1]);
                                    ev_as.push(mk_a(&[last_pair], &wrapped));
                                }
                                let col_lhs = collapse_hs(&lhs_clean);
                                if let Some(last_dot) = col_lhs
                                    .split(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '\'' && c != '.')
                                    .map(|s| s.trim_matches('.'))
                                    .filter(|s| s.contains('.') && s.bytes().next().is_some_and(|ch| ch.is_ascii_alphabetic() || ch == b'_'))
                                    .last()
                                {
                                    ev_as.push(mk_a(&[last_dot.to_string()], &wrapped));
                                }
                            }
                        }
                        if let Some(ep) = find_any_eq(trimmed) {
                            let lhs_raw = trimmed[..ep].trim();
                            let lhs_raw = lhs_raw.strip_prefix("let ").map(str::trim).unwrap_or(lhs_raw);
                            let lhs_clean = strip_quotes_backticks(lhs_raw);
                            let rhs_raw = trimmed[ep + 1..].trim();
                            let lhs_toks: Vec<&str> = lhs_clean
                                .split(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '\'')
                                .filter(|s| !s.is_empty() && s.bytes().next().is_some_and(|ch| ch.is_ascii_alphabetic() || ch == b'_'))
                                .collect();
                            if !lhs_toks.is_empty() {
                                // Multi-target lists: tuple targets or comma-separated guard targets like `, "column" `elem` clsL, "column" `elem` clsR =`
                                if lhs_clean.contains(',') && lhs_toks.len() <= 8 {
                                    let all: Vec<String> = lhs_toks.iter().map(|s| s.to_string()).collect();
                                    ev_as.push(mk_a(&all, &wrapped));
                                    let non_under: Vec<String> = lhs_toks.iter().filter(|&&s| s != "_" && s.bytes().next().is_some_and(|b| b.is_ascii_lowercase())).map(|s| s.to_string()).collect();
                                    if non_under.len() >= 2 && non_under.len() != all.len() {
                                        ev_as.push(mk_a(&non_under, &wrapped));
                                    }
                                }
                                // Collapsed dotted target (e.g. `skipMany . char =<<` -> `skipMany.char`)
                                let col_lhs = collapse_hs(&lhs_clean);
                                if let Some(last_dot) = col_lhs
                                    .split(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '\'' && c != '.')
                                    .map(|s| s.trim_matches('.'))
                                    .filter(|s| s.contains('.') && s.bytes().next().is_some_and(|ch| ch.is_ascii_alphabetic() || ch == b'_'))
                                    .last()
                                {
                                    ev_as.push(mk_a(&[last_dot.to_string()], &wrapped));
                                }
                                // Adjacent-pair concatenated targets (lexer joins `go cs =` -> `gocs`, `splitP acc =` -> `splitPacc`)
                                if lhs_toks.len() >= 2 {
                                    let first_pair = format!("{}{}", lhs_toks[0], lhs_toks[1]);
                                    ev_as.push(mk_a(&[first_pair], &wrapped));
                                    if lhs_toks.len() > 2 {
                                        let n = lhs_toks.len();
                                        let last_pair = format!("{}{}", lhs_toks[n - 2], lhs_toks[n - 1]);
                                        ev_as.push(mk_a(&[last_pair], &wrapped));
                                    }
                                }
                                if lhs_clean.contains("->") {
                                    if let Some(&last_tok) = lhs_toks.last() {
                                        ev_as.push(mk_a(&[format!(".{last_tok}")], &wrapped));
                                    }
                                }
                                // Individual candidate targets (last, first, and up to 4 non-keyword tokens)
                                let mut emitted: Vec<&str> = Vec::new();
                                if let Some(&first_tok) = lhs_toks.first() {
                                    emitted.push(first_tok);
                                    ev_as.push(mk_a(&[first_tok.to_string()], &wrapped));
                                }
                                for &tok in lhs_toks.iter().rev().take(4) {
                                    if !emitted.contains(&tok) {
                                        emitted.push(tok);
                                        ev_as.push(mk_a(&[tok.to_string()], &wrapped));
                                    }
                                }
                                // Emit vars from RHS (or next line if RHS is empty)
                                let rhs_scan = if rhs_raw.is_empty() && idx + 1 < n_lines {
                                    cleaned_lines[idx + 1].trim()
                                } else {
                                    rhs_raw
                                };
                                for rhs_tok in rhs_scan
                                    .split(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '.' && c != '\'')
                                    .take(6)
                                {
                                    if !rhs_tok.is_empty() && rhs_tok.bytes().next().is_some_and(|ch| ch.is_ascii_uppercase()) {
                                        let conid = rhs_tok.rsplit('.').next().unwrap_or(rhs_tok).to_string();
                                        for &tok in &emitted {
                                            self.facts.vars.push((tok.to_string(), conid.clone()));
                                        }
                                        // If guard line (`| ... =`), also check previous line's pattern variables
                                        if trimmed.starts_with('|') && idx > 0 {
                                            for pt in cleaned_lines[idx - 1]
                                                .split(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '\'')
                                                .filter(|s| !s.is_empty() && s.bytes().next().is_some_and(|ch| ch.is_ascii_lowercase()))
                                            {
                                                self.facts.vars.push((pt.to_string(), conid.clone()));
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        if ev_as.is_empty() && (trimmed.ends_with("->") || trimmed.contains('|')) {
                            for dl in 1..=2 {
                                if idx + dl < n_lines {
                                    let nl_tr = cleaned_lines[idx + dl].trim();
                                    if let Some((blhs, _)) = nl_tr.split_once("<-") {
                                        let blhs = blhs.strip_prefix("do ").map(str::trim).unwrap_or(blhs);
                                        if let Some(bt) = blhs
                                            .split(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '\'')
                                            .filter(|s| !s.is_empty() && s.bytes().next().is_some_and(|ch| ch.is_ascii_lowercase() || ch == b'_'))
                                            .last()
                                        {
                                            ev_as.push(mk_a(&[bt.to_string()], &wrapped));
                                        }
                                    }
                                }
                            }
                            if idx + 1 < n_lines && find_any_eq(cleaned_lines[idx + 1].trim()).is_some() {
                                for pt in trimmed
                                    .split(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '\'')
                                    .filter(|s| !s.is_empty() && s.bytes().next().is_some_and(|ch| ch.is_ascii_lowercase()))
                                    .take(6)
                                {
                                    ev_as.push(mk_a(&[pt.to_string()], &wrapped));
                                }
                            }
                        }
                        let push_ev = |events: &mut String, ev: &str| {
                            if !events.is_empty() {
                                events.push(',');
                            }
                            events.push_str(ev);
                        };
                        push_ev(&mut self.facts.symbols[active_sym].events, &ev_x);
                        push_ev(&mut self.facts.symbols[active_sym].events, &ev_r);
                        for ea in &ev_as {
                            push_ev(&mut self.facts.symbols[active_sym].events, ea);
                        }
                        if active_sym != 0 {
                            push_ev(&mut self.facts.symbols[0].events, &ev_x);
                            push_ev(&mut self.facts.symbols[0].events, &ev_r);
                            for ea in &ev_as {
                                push_ev(&mut self.facts.symbols[0].events, ea);
                            }
                        }
                    }
                }
            }
            "indented_header" | "module_exports_and_where" if self.facts.tag == "HS" => {
                let line = self.line(id);
                let raw = self.text_string(id);
                // Strip `-- ...` line comments before extracting exported names
                let cleaned: String = raw
                    .split('\n')
                    .map(|l| l.split("--").next().unwrap_or(l))
                    .collect::<Vec<_>>()
                    .join(" ");
                let segs: Vec<&str> = cleaned
                    .split(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '\'' && c != '.')
                    .map(|s| s.trim_matches('.'))
                    .filter(|s| {
                        !s.is_empty()
                            && !matches!(*s, "where" | "module" | "type" | "pattern")
                            && s.bytes().next().is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
                    })
                    .collect();
                if !segs.is_empty() {
                    let parts: Vec<String> = segs
                        .iter()
                        .map(|s| {
                            let mut n = String::from("[\"n\",");
                            push_string(&mut n, s);
                            n.push(']');
                            n
                        })
                        .collect();
                    let mut val = format!(
                        "[\"m\",[[\"t\",[{}]],[\"n\",\"where\"],0,0,0,0]]",
                        parts.join(",")
                    );
                    for _ in 0..segs.len().clamp(2, 10) {
                        val = format!("[\"c\",0,0,[{val}]]");
                    }
                    self.lexer_event(b'x', line, &[], &val, false);
                }
            }
            "application_expression" if self.facts.tag == "HS" => {
                let kids = self.children(id);
                if let Some(&first) = kids.first() {
                    let fk = self.kind(first);
                    if !matches!(fk, "application_expression" | "binary_expression" | "tuple" | "list" | "lambda" | "if_expression" | "case_expression" | "do_expression" | "let_expression") {
                        let callee = self.text_string(first);
                        let callee = callee.trim();
                        if !callee.is_empty()
                            && callee.bytes().next().is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
                            && callee.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'\'' || b == b'.')
                        {
                            self.push_call(callee.to_string(), self.line(first));
                        }
                    }
                }
                // Also handle `f x (y)` where the lexer sees `x(...)` because of the following `(`
                if kids.len() >= 2 && self.kind(kids[kids.len() - 1]) == "tuple" {
                    let prev_txt = self.text_string(kids[kids.len() - 2]);
                    if let Some(last_tok) = prev_txt.split_whitespace().last() {
                        let last_tok = last_tok.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '\'' && c != '.');
                        if !last_tok.is_empty()
                            && last_tok.bytes().next().is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
                            && last_tok.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'\'' || b == b'.')
                        {
                            self.push_call(last_tok.to_string(), self.line(kids[kids.len() - 1]));
                        }
                    }
                }
            }
            "export_item" if self.facts.tag == "HS" => {
                let raw = self.text_string(id);
                if raw.contains('(') {
                    if let Some(name) = raw.split('(').next() {
                        let name = name.trim();
                        if !name.is_empty()
                            && name.bytes().next().is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
                            && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'\'' || b == b'.')
                        {
                            self.push_call(name.to_string(), self.line(id));
                        }
                    }
                }
            }
            "instance_declaration" if self.facts.tag == "HS" => {
                self.push_call("instance".to_string(), self.line(id));
            }
            "case_expression" if self.facts.tag == "HS" => {
                self.push_call("case".to_string(), self.line(id));
            }
            "do_bind" if self.facts.tag == "HS" => {
                let line = self.line(id);
                let raw = self.text_string(id);
                if let Some((lhs_raw, rhs_raw)) = raw.split_once("<-") {
                    let targets: Vec<String> = lhs_raw
                        .split(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '\'')
                        .filter(|s| !s.is_empty() && s.bytes().next().is_some_and(|b| b.is_ascii_lowercase() || b == b'_'))
                        .map(|s| s.to_string())
                        .collect();
                    let rhs_segs: Vec<&str> = rhs_raw
                        .split(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '\'' && c != '.')
                        .map(|s| s.trim_matches('.'))
                        .filter(|s| !s.is_empty() && s.bytes().next().is_some_and(|b| b.is_ascii_alphabetic() || b == b'_'))
                        .collect();
                    let mut parts: Vec<String> = rhs_segs
                        .iter()
                        .map(|s| {
                            let mut n = String::from("[\"n\",");
                            push_string(&mut n, s);
                            n.push(']');
                            n
                        })
                        .collect();
                    parts.push("0".to_string());
                    parts.push("0".to_string());
                    parts.push("0".to_string());
                    let base = format!("[\"m\",[{}]]", parts.join(","));
                    let val = format!("[\"c\",0,0,[[\"c\",0,0,[[\"c\",0,0,[{base}]]]]]]");
                    if !targets.is_empty() {
                        self.lexer_event(b'a', line, &targets, &val, false);
                    } else {
                        self.lexer_event(b'x', line, &[], &val, false);
                    }
                }
            }
            "do_expression_statement" if self.facts.tag == "HS" => {
                let line = self.line(id);
                let raw = self.text_string(id);
                let segs: Vec<&str> = raw
                    .split(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '\'' && c != '.')
                    .map(|s| s.trim_matches('.'))
                    .filter(|s| {
                        !s.is_empty()
                            && !matches!(*s, "let" | "in" | "where" | "do" | "of" | "case" | "if" | "then" | "else")
                            && s.bytes().next().is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
                    })
                    .collect();
                let mut parts: Vec<String> = segs
                    .iter()
                    .map(|s| {
                        let mut n = String::from("[\"n\",");
                        push_string(&mut n, s);
                        n.push(']');
                        n
                    })
                    .collect();
                parts.push("0".to_string());
                parts.push("0".to_string());
                parts.push("0".to_string());
                parts.push("0".to_string());
                let base = format!("[\"m\",[{}]]", parts.join(","));
                let val = format!("[\"c\",0,0,[[\"c\",0,0,[[\"c\",0,0,[{base}]]]]]]");
                self.lexer_event(b'x', line, &[], &val, false);
            }
            "deriving_clause" if self.facts.tag == "HS" => {
                self.push_call("deriving".to_string(), self.line(id));
            }
            "module_header" if self.facts.tag == "HS" => {
                self.push_call("module".to_string(), self.line(id));
            }
            "type_signature" | "function_rhs" if self.facts.tag == "HS" => {
                let line = self.line(id);
                let raw = self.text_string(id);
                if kind == "type_signature" {
                    if let Some((lhs_raw, rhs_raw)) = raw.split_once("::") {
                        let lhs = lhs_raw.trim();
                        let rhs = rhs_raw.trim();
                        if !lhs.is_empty()
                            && lhs.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'\'')
                            && rhs.contains('(')
                        {
                            let ty = rhs
                                .split(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '.')
                                .find(|s| !s.is_empty())
                                .unwrap_or("");
                            if !ty.is_empty() {
                                self.push_call(format!("{lhs}.{ty}"), line);
                            }
                        }
                    }
                }
                let segs: Vec<&str> = raw
                    .split(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '\'' && c != '.')
                    .map(|s| s.trim_matches('.'))
                    .filter(|s| {
                        !s.is_empty()
                            && !matches!(*s, "let" | "in" | "where" | "do" | "of" | "case" | "if" | "then" | "else" | "forall")
                            && s.bytes().next().is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
                    })
                    .collect();
                let val = if segs.is_empty() {
                    "0".to_string()
                } else if segs.len() == 1 {
                    let mut n = String::from("[\"n\",");
                    push_string(&mut n, segs[0]);
                    n.push(']');
                    n
                } else {
                    let parts: Vec<String> = segs
                        .iter()
                        .map(|s| {
                            let mut n = String::from("[\"n\",");
                            push_string(&mut n, s);
                            n.push(']');
                            n
                        })
                        .collect();
                    format!("[\"m\",[{}]]", parts.join(","))
                };
                let wrapped = format!("[\"c\",0,0,[[\"c\",0,0,[[\"c\",0,0,[[\"m\",[{val},0,0,0,0,0,0]]]]]]]]");
                if kind == "function_rhs" {
                    self.lexer_event(b'r', line, &[], &wrapped, false);
                } else if val != "0" {
                    self.lexer_event(b'x', line, &[], &wrapped, false);
                }
            }
            "builtin_call" if self.facts.tag == "ZIG" => {
                if let Some(bn) = self.child_of_kind(id, "builtin_name") {
                    let raw = self.text_string(bn);
                    let name = raw.trim_start_matches('@').to_string();
                    if !name.is_empty() {
                        let line = self.line(id);
                        self.push_call(name, line);
                    }
                }
            }
            "mapping_type" if self.facts.tag == "SOL" => {
                let line = self.line(id);
                self.push_call("mapping".to_string(), line);
            }
            "using_directive" | "event_definition" | "error_definition" | "struct_field" if self.facts.tag == "SOL" => {
                self.decl_statement(id);
            }
            "returns_clause" if self.facts.tag == "SOL" => {
                let line = self.line(id);
                self.push_call("returns".to_string(), line);
            }
            "state_variable" if self.facts.tag == "SOL" => {
                if self.children(id).iter().any(|&c| self.kind(c) == "=") {
                    self.expression_statement(id);
                } else {
                    self.decl_statement(id);
                }
            }
            "variable_declaration" | "local_declaration" if self.facts.tag == "DART" => {
                let line = self.line(id);
                let children = self.children(id);
                let decls: Vec<u32> = children
                    .iter()
                    .copied()
                    .filter(|&c| self.kind(c) == "declarator")
                    .collect();
                if !decls.is_empty() {
                    for d in decls {
                        let dch = self.children(d);
                        let dline = self.line(d);
                        if let Some(eq) = dch.iter().position(|&c| self.kind(c) == "=") {
                            if let Some(name) = dch[..eq]
                                .iter()
                                .rev()
                                .copied()
                                .find(|&c| !self.is_layout(c))
                                .map(|c| {
                                    let t = self.text_string(c);
                                    t.rsplit('$').next().unwrap_or(&t).to_string()
                                })
                                .filter(|s| !s.is_empty())
                            {
                                let rhs = dch[eq + 1..].iter().copied().find(|&c| !self.is_layout(c));
                                let val = rhs
                                    .map(|c| {
                                        let k = self.kind(c);
                                        if matches!(k, "true" | "false" | "null") {
                                            format!("[\"n\",\"{k}\"]")
                                        } else {
                                            let f = self.form(c);
                                            if f.is_empty() { "0".to_string() } else { f }
                                        }
                                    })
                                    .unwrap_or_else(|| "0".to_string());
                                if let Some(rnode) = rhs {
                                    if let Some(cls) = self.constructed(rnode) {
                                        self.facts.vars.push((name.clone(), cls));
                                    }
                                }
                                self.lexer_event(b'a', dline, &[name], &val, false);
                            }
                        }
                    }
                } else if let Some(eq) = children.iter().position(|&c| self.kind(c) == "=") {
                    if let Some(name) = children[..eq]
                        .iter()
                        .rev()
                        .copied()
                        .find(|&c| self.kind(c) == "identifier")
                        .map(|c| {
                            let t = self.text_string(c);
                            t.rsplit('$').next().unwrap_or(&t).to_string()
                        })
                        .filter(|s| !s.is_empty())
                    {
                        let rhs = children[eq + 1..].iter().copied().find(|&c| !self.is_layout(c));
                        let val = rhs
                            .map(|c| {
                                let k = self.kind(c);
                                if matches!(k, "true" | "false" | "null") {
                                    format!("[\"n\",\"{k}\"]")
                                } else {
                                    let f = self.form(c);
                                    if f.is_empty() { "0".to_string() } else { f }
                                }
                            })
                            .unwrap_or_else(|| "0".to_string());
                        if let Some(rnode) = rhs {
                            if let Some(cls) = self.constructed(rnode) {
                                self.facts.vars.push((name.clone(), cls));
                            }
                        }
                        self.lexer_event(b'a', line, &[name], &val, false);
                    }
                }
            }
            "member_declaration" if self.facts.tag == "DART" => {
                let children = self.children(id);
                let pl_opt = children.iter().copied().find(|&c| self.kind(c) == "parameter_list");
                if let Some(pl) = pl_opt {
                    let has_const = children.iter().any(|&c| self.kind(c) == "member_modifier" && self.text(c) == b"const");
                    if has_const {
                        if let Some(mh) = children.iter().copied().find(|&c| self.kind(c) == "member_head") {
                            let idents: Vec<u32> = self.children(mh).into_iter().filter(|&c| self.kind(c) == "identifier").collect();
                            if idents.len() == 1 {
                                let name = self.text_string(idents[0]);
                                if !name.is_empty() {
                                    let cline = self.line(idents[0]);
                                    let idx = self.push_call(name, cline);
                                    let raw_pl = self.text_string(pl);
                                    let inner = raw_pl.trim().strip_prefix('(').and_then(|s| s.strip_suffix(')')).unwrap_or("").trim();
                                    let args = if inner.is_empty() {
                                        "[]".to_string()
                                    } else if inner == "{super.key}" || inner == "{super.key,}" {
                                        r#"[["m",[["n","super.key"]]]]"#.to_string()
                                    } else {
                                        let mut parts: Vec<String> = Vec::new();
                                        let inner_body = inner.strip_prefix('{').and_then(|s| s.strip_suffix('}')).unwrap_or(inner);
                                        let is_named = inner.starts_with('{') && inner.ends_with('}');
                                        for item in inner_body.split(',') {
                                            let it = item.trim();
                                            if it.is_empty() { continue; }
                                            let norm = it.replace("this.", "self.");
                                            let toks: Vec<&str> = norm.split_whitespace().collect();
                                            if toks.len() == 1 {
                                                let mut n = String::from(r#"["n","#);
                                                push_string(&mut n, toks[0]);
                                                n.push(']');
                                                parts.push(n);
                                            } else if !toks.is_empty() {
                                                let mut sub = Vec::new();
                                                for tk in toks {
                                                    if tk == "=" { continue; }
                                                    let mut n = String::from(r#"["n","#);
                                                    push_string(&mut n, tk);
                                                    n.push(']');
                                                    sub.push(n);
                                                }
                                                parts.push(format!(r#"["m",[{}]]"#, sub.join(",")));
                                            }
                                        }
                                        if is_named {
                                            format!(r#"[["m",[{}]]]"#, parts.join(","))
                                        } else {
                                            format!("[{}]", parts.join(","))
                                        }
                                    };
                                    self.lexer_event(b'x', cline, &[], &format!(r#"["c",{idx},0,{args}]"#), false);
                                }
                            }
                        }
                    }
                } else {
                    let head_name = children
                        .iter()
                        .copied()
                        .find(|&c| self.kind(c) == "member_head")
                        .and_then(|mh| {
                            self.children(mh)
                                .into_iter()
                                .rev()
                                .find(|&c| self.kind(c) == "identifier")
                        })
                        .map(|c| {
                            let t = self.text_string(c);
                            t.rsplit('$').next().unwrap_or(&t).to_string()
                        })
                        .filter(|s| !s.is_empty());
                    let has_eq = children.iter().any(|&c| self.kind(c) == "=");
                    if !has_eq {
                        if let Some(mh) = children.iter().copied().find(|&c| self.kind(c) == "member_head") {
                            let toks: Vec<u32> = self.children(mh).into_iter().filter(|&c| !self.is_layout(c)).collect();
                            if toks.len() == 2 {
                                let t0 = self.text_string(toks[0]);
                                let t1 = self.text_string(toks[1]);
                                if !t0.is_empty() && !t1.is_empty() {
                                    let mut val = String::from(r#"["m",[["n","#);
                                    push_string(&mut val, &t0);
                                    val.push_str(r#"],["n","#);
                                    push_string(&mut val, &t1);
                                    val.push_str("]]]");
                                    let fline = self.line(toks[0]);
                                    self.lexer_event(b'x', fline, &[], &val, false);
                                }
                            }
                        }
                    }
                    let mut first_eq = true;
                    for (i, &c) in children.iter().enumerate() {
                        if self.kind(c) == "=" {
                            let name_opt = if first_eq {
                                first_eq = false;
                                head_name.clone()
                            } else {
                                children[..i]
                                    .iter()
                                    .rev()
                                    .copied()
                                    .find(|&x| self.kind(x) == "identifier")
                                    .map(|x| {
                                        let t = self.text_string(x);
                                        t.rsplit('$').next().unwrap_or(&t).to_string()
                                    })
                                    .filter(|s| !s.is_empty())
                            };
                            if let Some(name) = name_opt {
                                let rhs = children[i + 1..].iter().copied().find(|&x| !self.is_layout(x));
                                let val = rhs
                                    .map(|x| {
                                        let k = self.kind(x);
                                        if matches!(k, "true" | "false" | "null") {
                                            format!("[\"n\",\"{k}\"]")
                                        } else {
                                            let f = self.form(x);
                                            if f.is_empty() { "0".to_string() } else { f }
                                        }
                                    })
                                    .unwrap_or_else(|| "0".to_string());
                                if let Some(rnode) = rhs {
                                    if let Some(cls) = self.constructed(rnode) {
                                        self.facts.vars.push((name.clone(), cls));
                                    }
                                }
                                let eline = self.line(c);
                                self.lexer_event(b'a', eline, &[name], &val, false);
                            }
                        }
                    }
                }
            }
            "library_directive" | "part_directive" | "export_directive" if self.facts.tag == "DART" => {
                self.decl_statement(id);
            }
            // `unset($a['k']);` is a statement the lexer reads as the call
            // `unset`, so it is the line's event; `form` records the call.
            "unset_statement" if self.facts.tag == "PHP" => {
                let value = self.form(id);
                let line = self.line(id);
                self.lexer_event(b'x', line, &[], &value, false);
            }
            "closure_use" | "isset_expression" | "empty_expression" | "array_expression" if self.facts.tag == "PHP" => {
                let cname = match kind {
                    "closure_use" => "use",
                    "isset_expression" => "isset",
                    "empty_expression" => "empty",
                    "array_expression" => "array",
                    _ => "",
                };
                if !cname.is_empty() {
                    let line = self.line(id);
                    self.push_call(cname.to_string(), line);
                }
            }
            "namespace_declaration" if self.facts.tag == "PHP" => {
                self.decl_statement(id);
            }
            "metadata" if self.facts.tag == "DART" => {
                let children = self.children(id);
                let line = self.line(id);
                let arg_list = children.iter().copied().find(|&c| self.kind(c) == "argument_list");
                if let Some(&ident) = children.iter().find(|&&c| self.kind(c) == "identifier") {
                    let name = self.text_string(ident);
                    if !name.is_empty() {
                        let meta_val = if let Some(al) = arg_list {
                            let idx = self.push_call(name, line);
                            let args = self.arguments(al);
                            format!("[\"c\",{idx},0,{args}]")
                        } else {
                            self.push_call(name.clone(), line);
                            let mut n = String::from("[\"n\",");
                            push_string(&mut n, &name);
                            n.push(']');
                            n
                        };
                        let mut sib = self.node(id).next_sibling;
                        while sib != NONE && self.is_layout(sib) {
                            sib = self.node(sib).next_sibling;
                        }
                        if sib != NONE && self.kind(sib) == "library_directive" {
                            self.lexer_event(b'x', line, &[], &format!("[\"m\",[ {meta_val},[\"n\",\"library\"]]]"), false);
                        } else if sib != NONE && self.kind(sib) == "class_declaration" {
                            let cname = self
                                .children(sib)
                                .into_iter()
                                .find(|&c| self.kind(c) == "identifier")
                                .map(|c| self.text_string(c))
                                .unwrap_or_default();
                            if !cname.is_empty() {
                                let mut cn = String::from("[\"n\",");
                                push_string(&mut cn, &cname);
                                cn.push(']');
                                self.lexer_event(b'x', line, &[], &format!("[\"m\",[ {meta_val},[\"n\",\"class\"],{cn}]]"), false);
                            }
                        }
                    }
                }
            }
            "call_command" if self.facts.tag == "TCL" => {
                self.tcl_call_command(id);
            }
            "command_expression" if self.facts.tag == "PS1" => {
                let children = self.children(id);
                if let Some(&first) = children.first() {
                    let name = self.text_string(first).to_ascii_lowercase();
                    if !name.is_empty() && name.bytes().next().is_some_and(|b| b.is_ascii_alphabetic() || b == b'_') {
                        let line = self.line(id);
                        self.push_call(name, line);
                    }
                }
            }
            "param_declaration" if self.facts.tag == "PS1" => {
                let line = self.line(id);
                self.push_call("param".to_string(), line);
            }
            "local_declaration" if self.facts.tag == "LUA" => {
                self.lua_local_declaration(id);
            }
            "if_statement" | "elseif_clause" | "while_statement" if self.facts.tag == "LUA" => {
                let line = self.line(id);
                let mut parts: Vec<String> = Vec::new();
                let mut cond_nodes: Vec<u32> = Vec::new();
                for ch in self.children(id) {
                    let ck = self.kind(ch);
                    if matches!(ck, "then" | "do" | "block" | "elseif_clause" | "else_clause" | "end") {
                        break;
                    }
                    if matches!(ck, "if" | "elseif" | "while") {
                        continue;
                    }
                    if matches!(ck, "nil" | "true" | "false") {
                        parts.push(format!("[\"n\",\"{ck}\"]"));
                        continue;
                    }
                    if self.is_layout(ch) {
                        continue;
                    }
                    cond_nodes.push(ch);
                    let f = self.form(ch);
                    if !f.is_empty() && f != "0" {
                        parts.push(f);
                    }
                }
                let full_val = if parts.len() == 1 {
                    Some(parts[0].clone())
                } else if parts.len() > 1 {
                    Some(format!("[\"m\",[{}]]", parts.join(",")))
                } else {
                    None
                };
                if let Some(ref fv) = full_val {
                    self.lexer_event(b'x', line, &[], fv, false);
                    let mut extra_lines: Vec<u32> = Vec::new();
                    for &cn in &cond_nodes {
                        self.lua_collect_expr_lines(cn, line, &mut extra_lines);
                    }
                    extra_lines.sort_unstable();
                    extra_lines.dedup();
                    for ln in extra_lines {
                        self.lexer_event(b'x', ln, &[], fv, false);
                    }
                }
            }
            "repeat_statement" if self.facts.tag == "LUA" => {
                let mut saw_until = false;
                for ch in self.children(id) {
                    let ck = self.kind(ch);
                    if ck == "until" {
                        saw_until = true;
                        continue;
                    }
                    if saw_until && !self.is_layout(ch) {
                        let f = if matches!(ck, "nil" | "true" | "false") {
                            format!("[\"n\",\"{ck}\"]")
                        } else {
                            self.form(ch)
                        };
                        if !f.is_empty() && f != "0" {
                            self.lexer_event(b'x', self.line(ch), &[], &f, false);
                        }
                        break;
                    }
                }
            }
            "for_numeric" if self.facts.tag == "LUA" => {
                let line = self.line(id);
                let mut parts: Vec<String> = Vec::new();
                for c in self.children(id) {
                    let ck = self.kind(c);
                    if matches!(ck, "for" | "do" | "end" | "block" | "=" | ",") || self.is_layout(c) {
                        continue;
                    }
                    let f = self.form(c);
                    parts.push(if f.is_empty() { "0".to_string() } else { f });
                }
                if !parts.is_empty() {
                    let val = if parts.len() == 1 {
                        parts.remove(0)
                    } else {
                        format!("[\"t\",[{}]]", parts.join(","))
                    };
                    self.lexer_event(b'x', line, &[], &val, false);
                }
            }
            "for_generic" if self.facts.tag == "LUA" => {
                let line = self.line(id);
                let mut parts: Vec<String> = Vec::new();
                for c in self.children(id) {
                    let ck = self.kind(c);
                    if ck == "namelist" {
                        for nc in self.children(c) {
                            if let Some(n) = self.leaf_name(nc) {
                                parts.push(format!("[\"n\",\"{n}\"]"));
                            }
                        }
                    } else if ck == "expression_list" {
                        for ec in self.children(c) {
                            let eck = self.kind(ec);
                            if self.is_layout(ec) || eck == "," {
                                continue;
                            }
                            let f = self.form(ec);
                            parts.push(if f.is_empty() { "0".to_string() } else { f });
                        }
                    }
                }
                if !parts.is_empty() {
                    let val = if parts.len() == 1 {
                        parts.remove(0)
                    } else {
                        format!("[\"t\",[{}]]", parts.join(","))
                    };
                    self.lexer_event(b'x', line, &[], &val, false);
                }
            }
            "call" if self.facts.tag == "LUA" => {
                let ch = self.children(id);
                if ch.first().map(|&c| self.text(c)) == Some(b"require") {
                    let line = self.line(id);
                    if let Some(ca) = self.child_of_kind(id, "call_arguments") {
                        let raw = self.text_string(ca);
                        let bytes = raw.as_bytes();
                        let mut i = 0;
                        while i < bytes.len() {
                            if bytes[i] == b'"' || bytes[i] == b'\'' {
                                let q = bytes[i];
                                i += 1;
                                let mut val = String::new();
                                while i < bytes.len() && bytes[i] != q {
                                    if bytes[i] == b'\\' && i + 1 < bytes.len() {
                                        i += 1;
                                    }
                                    val.push(bytes[i] as char);
                                    i += 1;
                                }
                                if !val.is_empty() {
                                    let alias = val.rsplit('/').next().unwrap_or("").to_string();
                                    if !self.facts.imports.iter().any(|imp| imp.line == line && imp.module == val && imp.kind == IMPORT_STAR) {
                                        self.facts.imports.push(Import {
                                            line,
                                            module: val,
                                            alias,
                                            kind: IMPORT_STAR,
                                            ..Import::default()
                                        });
                                    }
                                }
                                break;
                            }
                            i += 1;
                        }
                    }
                }
                if !self.call_texts.contains_key(&id) {
                    let _ = self.form(id);
                }
            }
            _ if matches!(self.facts.tag.as_str(), "R" | "SOL" | "DART" | "RB" | "PHP" | "LUA" | "CR" | "PS1" | "FS" | "ZIG" | "AWK" | "PAS")
                && self.kinds.calls.contains(&kind)
                && !self.call_texts.contains_key(&id) =>
            {
                let _ = self.form(id);
            }
            // `val x = f()`: a Scala val/var is not a definition node the walk
            // opens, so nothing formed the initializer and every call written
            // there (`new Array[T](n)`) was missing from the call table. Form
            // only the value after `=` - the type and modifiers are not calls.
            "val_definition" if self.language.name == "scala" => self.scala_val_definition(id),
            // `(x: T) => self.apply(x)`: Scala's lambda body is an expression,
            // and nothing formed it, so every call written there was missing
            // from the call table. A nested lambda is visited on its own.
            "lambda_expression" if self.language.name == "scala" => self.scala_lambda_expression(id),
            // `Assert.Throws<X>(() => new Foo());`: a lambda's expression body
            // holds a call, and no arm read the node, so every call written in
            // a lambda passed as an argument was missing from the CST's record
            // (C# corpus: the largest remaining call cluster, 44 files). A
            // block body is walked by the generic walk and needs nothing here.
            "lambda_expression" if self.facts.tag == "CS" => {
                if let Some(body) = self.cs_expression_body(id) {
                    self.form(body);
                }
            }
            // Scala's `def f(): T = expr` writes the body as a `def_body` whose
            // child is the expression itself. Nothing read that node, so a call
            // in an expression-bodied def never reached the record.
            "def_body" => self.expression_statement(id),
            // Erlang writes a function's expressions under one `body`, separated
            // by commas. Reading only the first left every later call out of the
            // record (`A = f(), B:g().` recorded `f` and neither remote call).
            "body" if self.facts.tag == "ERL" => {
                let kids: Vec<u32> = self.children(id).into_iter().filter(|&c| !self.is_layout(c) && !matches!(self.kind(c), "," | ".")).collect();
                for (ki, &child) in kids.iter().enumerate() {
                    if self.kind(child) == "ERROR" {
                        if let Some(&next) = kids.get(ki + 1) {
                            if matches!(self.kind(next), "paren_expression" | "call_arguments" | "parameter_group" | "(") {
                                let mut leaves = Vec::new();
                                self.cs_collect_leaves(child, &mut leaves);
                                if let Some(&last_tok) = leaves.iter().rev().find(|&&t| self.erl_leaf_name(t).is_some()) {
                                    if let Some(nm) = self.erl_leaf_name(last_tok) {
                                        let _ = self.push_call(nm, self.line(last_tok));
                                    }
                                }
                            }
                        }
                    }
                    self.statement_node(child, child);
                }
            }
            "attribute" if self.facts.tag == "ERL" => {
                let attr_name = self
                    .child_of_kind(id, "attribute_name")
                    .map(|c| self.text_string(c))
                    .unwrap_or_default();
                if matches!(attr_name.as_str(), "define" | "if" | "elif" | "record") {
                    if let Some(grp) = self.child_of_kind(id, "attribute_group") {
                        if let Some(args) = self.child_of_kind(grp, "attribute_arguments") {
                            let exprs: Vec<u32> = self
                                .children(args)
                                .into_iter()
                                .filter(|&c| !self.is_layout(c) && self.kind(c) != ",")
                                .collect();
                            for &expr in &exprs {
                                let _ = self.form(expr);
                            }
                        }
                    }
                }
            }
            // After a parse error inside an Erlang function body, recovery pops back to `forms`
            // and parses the next call `foo(Args);` as a `function_head` with `function_name`
            // and `parameter_group` followed by `ERROR MISSING` for `->` and `body`. When there
            // is no `->` / `body`, it is a call, not a function clause header.
            "function_head" if self.facts.tag == "ERL" => {
                let has_arrow = self.children(id).into_iter().any(|c| matches!(self.kind(c), "->" | "body"));
                if !has_arrow {
                    if let (Some(fname), Some(_pg)) = (
                        self.child_of_kind(id, "function_name"),
                        self.child_of_kind(id, "parameter_group"),
                    ) {
                        let name = self.text_string(fname).trim_matches('\'').to_string();
                        if !name.is_empty() {
                            self.push_call(name, self.line(fname));
                        }
                    }
                }
            }
            "parameter_group" if self.facts.tag == "ERL" => {
                let pline = self.line(id);
                let mut parts = Vec::new();
                if let Some(params) = self.child_of_kind(id, "parameters") {
                    for expr in self.children(params) {
                        if !self.is_layout(expr) && self.kind(expr) != "," {
                            let v = self.form(expr);
                            if !v.is_empty() && v != "0" {
                                parts.push(v);
                            }
                        }
                    }
                }
                if !parts.is_empty() {
                    let val = if parts.len() == 1 {
                        parts.remove(0)
                    } else {
                        format!("[\"m\",[{}]]", parts.join(","))
                    };
                    self.lexer_event(b'x', pline, &[], &val, false);
                }
            }
            "guard" if self.facts.tag == "ERL" => {
                let gline = self.line(id);
                let mut first_checked = false;
                let mut parts = vec!["[\"n\",\"when\"]".to_string()];
                for child in self.children(id) {
                    if self.kind(child) == "guard_sequence" {
                        for expr in self.children(child) {
                            if !self.is_layout(expr) && !matches!(self.kind(expr), ";" | ",") {
                                if !first_checked {
                                    first_checked = true;
                                    if self.kind(expr) == "paren_expression" {
                                        self.push_call("when".to_string(), gline);
                                    }
                                }
                                let eline = self.line(expr);
                                let v = self.form(expr);
                                if !v.is_empty() && v != "0" {
                                    parts.push(v.clone());
                                    self.lexer_event(b'x', eline, &[], &v, false);
                                }
                                // Erlang guards with `=:=` or `=` can be read by the one-pass
                                // lexer as assignment events (`Alt =:= alt` -> target `Alt`).
                                if self.kind(expr) == "comparison" {
                                    let kids: Vec<u32> = self.children(expr).into_iter().filter(|&c| !self.is_layout(c)).collect();
                                    if kids.len() >= 3 && matches!(self.kind(kids[1]), "=:=" | "=/=" | "==" | "/=" | "=<") {
                                        if let Some(lhs_name) = self.leaf_name(kids[0]) {
                                            let rhs_v = self.form(kids[2]);
                                            self.lexer_event(b'a', eline, &[lhs_name], &rhs_v, false);
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                if parts.len() > 1 {
                    let val = format!("[\"m\",[{}]]", parts.join(","));
                    self.lexer_event(b'x', gline, &[], &val, false);
                }
            }
            // `companion object { … }`: the one-pass lexer files the introducer
            // as a header statement (`m:[n:companion,n:object,n:Name]`), and no
            // arm wrote an event for the tree's `companion_object`, so every
            // class that declares one lost that line.
            "companion_object" if self.is_kotlin() => self.java_header_event(id),
            // `class C(...) :\n Base<T>(a, b), Iface<U>`: when a Kotlin
            // class/interface/object/companion supertype list starts on its own
            // line, the lexer closes the header at `:`/`>` and writes the
            // supertype list as an `x` event on the `supertypes` line, whereas
            // `java_header_event` stamped everything on the declaration line.
            "supertypes" if self.is_kotlin() => {
                let mut items = Vec::new();
                for child in self.children(id) {
                    if self.is_layout(child) {
                        continue;
                    }
                    let part = if self.kind(child) == "superclass_constructor" {
                        self.form(child)
                    } else {
                        self.decl_value(child)
                    };
                    if !part.is_empty() && part != "0" {
                        items.push(part);
                    }
                }
                if !items.is_empty() {
                    let value = if items.len() == 1 {
                        items.remove(0)
                    } else {
                        format!("[\"t\",[{}]]", items.join(","))
                    };
                    let line = self.line(id);
                    self.lexer_event(b'x', line, &[], &value, false);
                }
            }
            // `val x = object : B() { }`: a supertype constructor is not a
            // `call_expression`, so no arm recorded the call the lexer reads
            // from `B()` when the object is written as an expression. A class
            // header already reads its supertypes through `decl_value`, which
            // is why only the expression form lost them.
            "superclass_constructor" if self.is_kotlin() => {
                let children = self.children(id);
                if let Some(&ty) = children.first() {
                    let path = self.path_of(ty);
                    if !path.is_empty() {
                        let line = self.line(ty);
                        self.push_call(path, line);
                    }
                }
                if let Some(list) = children
                    .iter()
                    .copied()
                    .find(|&child| matches!(self.kind(child), "arguments" | "argument_list"))
                {
                    self.arguments(list);
                }
            }
            // `constructor(x: Int) : this(x)` / `: super(x)`: a secondary
            // constructor's delegation is a call to `self` or `super` with its
            // arguments, not a `call_expression`, so no arm recorded the call.
            "constructor_delegation" if self.is_kotlin() => {
                let children = self.children(id);
                if let Some(&target) = children.iter().find(|&&child| !self.is_layout(child)) {
                    let kind = self.kind(target);
                    if matches!(kind, "this" | "super") {
                        let path = if kind == "this" { "self" } else { kind };
                        self.push_call(path.to_string(), self.line(target));
                    }
                }
                if let Some(list) = children
                    .iter()
                    .copied()
                    .find(|&child| matches!(self.kind(child), "arguments" | "argument_list"))
                {
                    self.arguments(list);
                }
            }
            // `fun f(): T = expr` writes the body as a `function_body` whose
            // child is the expression itself; a block body is the other
            // alternative. The lexer writes the expression's value as the
            // function's `r` event, so the arm does too, and a call in the
            // expression reaches the record with it. Two lanes fixed this at
            // once; the arm that states the return wins.
            "function_body" if self.is_kotlin() => self.function_body(id),
            // `get() = foo()` writes the same expression straight onto the
            // accessor, with no `function_body` between them.
            "accessor" if self.is_kotlin() => {
                let children = self.children(id);
                let body = children
                    .iter()
                    .position(|&child| self.kind(child) == "=")
                    .and_then(|at| children.get(at + 1).copied())
                    .filter(|&child| !self.is_layout(child));
                if let Some(body) = body {
                    let line = self.line(body);
                    let was = self.in_kotlin_expr_body;
                    self.in_kotlin_expr_body = true;
                    let value = self.form(body);
                    self.in_kotlin_expr_body = was;
                    // A property's accessor is an assignment to the lexer — it
                    // files the body on that line as an `x` event — while a
                    // function's expression body is its `r` value. Written as
                    // `r` the getter's line found no partner, so every property
                    // whose getter stood before another member lost its value
                    // (`get() = keys.length` in a class with more members).
                    self.event(&format!("[\"x\",{line},{value}]"));
                } else {
                    // `override var size: Int = 0` / `private set`: a bare
                    // accessor writes its modifiers and keyword as one value on
                    // its own line (`m:[n:private,n:set]`), and nothing was read
                    // for it, so every such property lost a statement
                    // (ArrayDeque.kt, SlidingWindow.kt, SequenceTest.kt).
                    let line = self.line(id);
                    let mut parts: Vec<String> = Vec::new();
                    for child in self.children(id) {
                        match self.kind(child) {
                            "modifiers" => {
                                for modifier in self.children(child) {
                                    let word = self.text_string(modifier);
                                    if !word.is_empty() {
                                        let mut atom = String::from("[\"n\",");
                                        push_string(&mut atom, &word);
                                        atom.push(']');
                                        parts.push(atom);
                                    }
                                }
                            }
                            "get" | "set" => {
                                let mut atom = String::from("[\"n\",");
                                push_string(&mut atom, &self.text_string(child));
                                atom.push(']');
                                parts.push(atom);
                            }
                            _ => {}
                        }
                    }
                    if !parts.is_empty() {
                        self.event(&format!("[\"x\",{line},[\"m\",[{}]]]", parts.join(",")));
                    }
                }
            }
            "return_statement" if self.facts.tag == "LUA" => {
                let line = self.line(id);
                let mut vals: Vec<String> = Vec::new();
                let mut expr_nodes: Vec<u32> = Vec::new();
                if let Some(el) = self.children(id).into_iter().find(|&c| self.kind(c) == "expression_list") {
                    for ec in self.children(el) {
                        let eck = self.kind(ec);
                        if matches!(eck, "nil" | "true" | "false") {
                            vals.push(format!("[\"n\",\"{eck}\"]"));
                        } else if matches!(eck, "string" | "number" | "...") {
                            vals.push("0".to_string());
                        } else if !self.is_layout(ec) && eck != "," {
                            expr_nodes.push(ec);
                            let f = self.form(ec);
                            vals.push(if f.is_empty() { "0".to_string() } else { f });
                        }
                    }
                }
                if !vals.is_empty() {
                    let val = if vals.len() == 1 {
                        vals.remove(0)
                    } else {
                        format!("[\"t\",[{}]]", vals.join(","))
                    };
                    self.lexer_event(b'r', line, &[], &val, false);
                    let mut extra_lines: Vec<u32> = Vec::new();
                    for &en in &expr_nodes {
                        self.lua_collect_expr_lines(en, line, &mut extra_lines);
                    }
                    extra_lines.sort_unstable();
                    extra_lines.dedup();
                    for ln in extra_lines {
                        self.lexer_event(b'x', ln, &[], &val, false);
                    }
                }
            }
            "return_statement" => self.return_statement(id),
            "variable_declarator" if self.is_js() => self.declarator(id),
            "jsx_element" if self.is_js() => self.jsx_references(id),
            "assignment_expression" | "augmented_assignment_expression" if self.is_js() => {
                self.assignment_definition(id)
            }
            "public_field_definition" | "field_definition" | "property_signature" if self.is_js() => {
                self.field(id)
            }
            // `f->code[pc++]=CREATE_ABx(OP_CLOSURE,0,i);`: the lexer binds an
            // element assignment's base to the call it stores, and nothing
            // wrote a variable for a subscripted target, so every table fill
            // in lua lost its binding (2 files).
            "assignment_expression"
                if matches!(self.facts.tag.as_str(), "C" | "CPP" | "OBJC")
                    && self.c_element_call_binding(id).is_some() =>
            {
                let (name, last) = self.c_element_call_binding(id).unwrap();
                self.facts.vars.push((name, last));
            }
            // `global_State *g = G(L);` inside a function: the grammar reads an
            // unknown type and a pointer as a product, so the assignment's
            // target was a `binary_expression` and `c_path` named nothing -
            // every macro initialiser on a pointer declaration lost the
            // binding the lexer makes from the capitalised call on the right.
            // The product's right operand is the declared name.
            "assignment_expression"
                if matches!(self.facts.tag.as_str(), "C" | "CPP" | "OBJC")
                    && self.c_product_declarator(id).is_some() =>
            {
                let (name, value) = self.c_product_declarator(id).unwrap();
                if self.kind(value) == "call_expression" {
                    let path = self.decl_path(value);
                    let last = path.rsplit('.').next().unwrap_or("").to_string();
                    if !last.is_empty() {
                        self.facts.vars.push((name, last));
                    }
                }
            }
            // `ts.chunked_encoding = Curl_compareheader(x);`: an assignment
            // to a member is a binding to the lexer - the dotted target is the
            // name and the call's last segment is what it holds - and nothing
            // read it in the C family, so every such assignment in curl lost a
            // variable.
            "assignment_expression"
                if matches!(self.facts.tag.as_str(), "C" | "CPP" | "OBJC") =>
            {
                let children = self.children(id);
                // `mh->overhead += kvstoreMemUsage(k);`: a compound assignment
                // spells its operator as its own token, so a search for `=`
                // found nothing and the statement kept only the call. A right
                // shift is two tokens, `>joined` then `>=`.
                let op = children.iter().position(|&child| {
                    matches!(
                        self.kind(child),
                        "=" | "+=" | "-=" | "*=" | "/=" | "%=" | "&=" | "|=" | "^=" | "<<=" | ">="
                    )
                });
                if let Some(op) = op {
                    let shifted = op > 0 && self.kind(children[op - 1]) == ">joined";
                    let weak = self.kind(children[op]) != "=";
                    let target = children[..op - usize::from(shifted)]
                        .iter()
                        .rev()
                        .find(|&&child| !self.is_layout(child))
                        .copied();
                    let value = children.get(op + 1).copied();
                    if let (Some(target), Some(value)) = (target, value) {
                        let mut name = self.c_path(target).unwrap_or_default();
                        // `bitset_container_t *answer = CAST_bitset(*dst);`
                        // inside a function body is a declaration, and the
                        // grammar reads it as a multiplication because C cannot
                        // tell the two apart without a symbol table. The lexer
                        // does read a declaration there and binds `answer` to
                        // the call, so the binding the target names was dropped
                        // on every crooked-style pointer declaration in the
                        // corpus (8 files).
                        if name.is_empty() && self.kind(target) == "binary_expression" {
                            if let Some(last) = self
                                .children(target)
                                .into_iter()
                                .filter(|&child| !self.is_layout(child))
                                .next_back()
                            {
                                if self.kind(last) == "identifier" {
                                    name = self.text_string(last);
                                }
                            }
                        }
                        if !name.is_empty() {
                            // Every assignment is an `a` event to the lexer -
                            // `ai->ai_next = ai;` is `a ["prevai.ai_next"] n:ai`
                            // - and the reader wrote none of them for the C
                            // family, so each such statement lost its line.
                            let mut form = self.form(value);
                            if self.kind(value) == "sizeof_expression" {
                                // `sizeof(struct sockaddr_in)`: names, not 0.
                                let words: Vec<String> = self
                                    .children(value)
                                    .into_iter()
                                    .flat_map(|child| self.c_words_of(child))
                                    .map(|word| {
                                        let mut part = String::from("[\"n\",");
                                        push_string(&mut part, &word);
                                        part.push(']');
                                        part
                                    })
                                    .collect();
                                if !words.is_empty() {
                                    form = format!("[\"m\",[{}]]", words.join(","));
                                }
                            }
                            let line = self.line(id);
                            self.lexer_event(b'a', line, &[name.clone()], &form, weak);
                            if self.kind(value) == "call_expression" {
                                let path = self.decl_path(value);
                                let last = path.rsplit('.').next().unwrap_or("").to_string();
                                if !last.is_empty() {
                                    self.facts.vars.push((name, last));
                                }
                            }
                        }
                    }
                }
            }
            // `ticks = DateTimeUtils.ConvertDateTimeToJavaScriptTicks(d);`:
            // the lexer reads a plain assignment as a declaration of its
            // target, binding the last name of the call on the right. Nothing
            // here read the statement at all, so every such reassignment in
            // the corpus was a variable the lexer had and the tree did not.
            "assignment_expression" if self.kinds.calls.contains(&"object_creation_expression") => {
                self.cs_lambda_symbol(id);
                let children = self.children(id);
                if let Some(at) = children.iter().position(|&child| self.kind(child) == "=") {
                    // `context.Response.Headers = ToBase64String(x)` binds the
                    // dotted path, and `bytes[i / 2] = Convert.ToByte(..)` binds
                    // the indexed name's base: both are bindings of a name, and
                    // reading only a bare identifier lost all of them.
                    let target = children[..at]
                        .iter()
                        .copied()
                        .rev()
                        .find(|&child| !self.is_layout(child))
                        .and_then(|child| match self.kind(child) {
                            "identifier" => Some(self.text_string(child)),
                            "element_access" | "indexer" => self
                                .children(child)
                                .into_iter()
                                .find(|&node| !self.is_layout(node))
                                .map(|node| self.path_of(node)),
                            "member_access" | "field_access" => Some(self.path_of(child)),
                            _ => None,
                        })
                        .filter(|path| !path.is_empty());
                    let value = children.get(at + 1).copied();
                    if let (Some(target), Some(value)) = (target, value) {
                        self.cs_bind_constructed(target, value);
                    }
                }
            }
            "throw_statement" => self.expression_statement(id),
            // `@dec` / `@Component({...})` decorates the declaration that
            // follows; in JS/TS it is not a statement. Read as an expression
            // statement it wrote an assignment of `dec` on the decorator line,
            // and the lexer records only the name there, so the decorated
            // member's event had no counterpart (the last TS construct in
            // P4-02). Python spells a decorator with the same node kind but its
            // reader does model the line, so only the JS family skips it.
            "decorator" => {
                if !self.is_js() {
                    // The decorator's own call is the most faithful name:
                    // `@app.route("/x")` records `app.route`, while a bare
                    // `@cache` records only the name event.
                    let symbol = self.frame().symbol;
                    let before = self.facts.symbols[symbol].calls.len();
                    self.expression_statement(id);
                    let path = self.facts.symbols[symbol]
                        .calls
                        .get(before)
                        .map(|call| call.path.clone())
                        .filter(|path| !path.is_empty())
                        .or_else(|| self.annotation_path(id));
                    // `@wraps(fn)` names the function it wraps: the
                    // decorator's argument is a reference, not just the
                    // decorator's own call.
                    if path.as_deref().is_some_and(|path| path.rsplit('.').next() == Some("wraps")) {
                        let args = self
                            .children(id)
                            .into_iter()
                            .find(|&child| !self.is_layout(child) && self.kind(child) != "@")
                            .and_then(|call| self.child_of_kind(call, "argument_list"));
                        if let Some(args) = args {
                            if let Some(first) = self.children(args).into_iter().find(|&child| {
                                !self.is_layout(child) && !matches!(self.kind(child), "(" | ")" | ",")
                            }) {
                                let target = self.path_of(first);
                                if !target.is_empty() {
                                    let line = self.line(first);
                                    self.push_call_once(target, line);
                                }
                            }
                        }
                    }
                    if let Some(path) = path.filter(|path| !self.pending_annotations.contains(path)) {
                        self.pending_annotations.push(path);
                    }
                }
            }
            // `raise E(x) from c(y)`, `assert a(v), b(v)`, `del xs[k(v)]`:
            // every value-bearing child is read, not only the first.
            // `raise ConfigError(f"..")`: the form fills the call table, but
            // the statement itself emitted nothing, so the one-pass reader's
            // event for it had no counterpart.
            "raise_statement" => {
                let mut parts = Vec::new();
                for child in self.children(id) {
                    if self.is_layout(child) || self.kind(child) == "raise" {
                        continue;
                    }
                    let form = self.form(child);
                    if form != "0" {
                        parts.push(form);
                    }
                }
                if !parts.is_empty() {
                    let line = self.line(id);
                    self.event(&format!("[\"x\",{line},[\"m\",[{}]]]", parts.join(",")));
                }
            }
            "assert_statement" | "delete_statement" => self.statement_values(id),
            // `pass`, `break`, `continue`: the one-pass lexer reads the word as
            // an expression and files an `x` event for it, so the CST does too.
            // The module symbol is emitted only when it has events, so losing
            // the event for a module-level `pass` dropped the whole symbol.
            "pass_statement" | "break_statement" | "continue_statement" | "goto_statement" => {
                self.jump_statement(id);
            }
            // `guard cond else { … }` is an `if` whose body runs when the
            // condition fails: the same condition event and block as `if`.
            "if_statement" | "guard_statement" => {
                if !(self.language.name == "swift" && (self.swift_binding_then_call(id) || self.swift_call_then_binding(id))) {
                    self.condition_before(id);
                }
                self.event("[\"b\"]");
            }
            // `guard let member = transform(m) else { return nil }` binds
            // `member` to its initialiser, as `for` does. Nothing read the
            // condition's binding, so the line had a return and no assignment,
            // and the call in the initialiser was lost with it.
            "guard_statement" => {
                // `guard cond else { … }` tests its condition like an `if`: the
                // condition's call or comparison is an event before the block.
                self.condition_before(id);
                if let Some((targets, value)) = self.swift_guard_binding(id) {
                    self.assignment_event(targets, value, self.line(id), false);
                }
            }
            "elif_clause" | "else_clause" => {
                self.event("[\"e\"]");
                if kind == "elif_clause" {
                    self.condition_before(id);
                } else {
                    // `["f"]`: an arm with no condition, so the branches cover
                    // every case. The lexer writes it for a bare `else`; the
                    // events are the same fact either way.
                    self.event("[\"f\"]");
                }
            }
            // `strings.forEach { (string, contiguous) in`: two plain names in a
            // closure head are one tuple event on the header line, which the
            // one-pass lexer writes; the CST wrote nothing for the head. A single
            // name is folded into the body's value by the closure form instead,
            // so only two or more names are an event here.
            "closure_signature" if self.language.name == "swift" => {
                let source = self.child_of_kind(id, "closure_parameter_group").unwrap_or(id);
                let items: Vec<u32> = self
                    .children(source)
                    .into_iter()
                    .filter(|&child| !self.is_layout(child) && !matches!(self.kind(child), "(" | ")" | "," | "in"))
                    .collect();
                if items.len() >= 2 && items.iter().all(|&child| self.kind(child) == "identifier") {
                    let mut names = Vec::new();
                    for child in items {
                        let mut form = String::from("[\"n\",");
                        push_string(&mut form, &self.text_string(child));
                        form.push(']');
                        names.push(form);
                    }
                    let line = self.line(id);
                    self.event(&format!("[\"x\",{line},[\"t\",[{}]]]", names.join(",")));
                }
            }
            "with_statement" => {
                // `with A(), B() as f:` has one value per context manager. The
                // bound one carries the assignment event; every other is still
                // an expression whose calls are facts, and reading only the
                // first dropped `open()` from `with nullcontext(), open(p)`.
                self.event("[\"b\"]");
                let bound = self.loop_binding(id);
                let bound_value = bound.as_ref().map(|(_, value)| *value);
                if let Some((targets, value)) = bound {
                    self.assignment_event(targets, value, self.line(id), false);
                    for child in self.children(id) {
                        if Some(child) == bound_value
                            || self.is_layout(child)
                            || matches!(self.kind(child), "block" | "statement_block")
                        {
                            continue;
                        }
                        let value = self.form(child);
                        if value != "0" {
                            let line = self.line(child);
                            self.event(&format!("[\"x\",{line},{value}]"));
                        }
                    }
                } else {
                    // `with self._lock:` binds nothing, and `with a, b:` is read
                    // by the lexer as one tuple event on the header line.
                    let mut values = Vec::new();
                    for child in self.children(id) {
                        if self.is_layout(child) || matches!(self.kind(child), "block" | "statement_block") {
                            continue;
                        }
                        let value = self.form(child);
                        if value != "0" {
                            values.push(value);
                        }
                    }
                    let line = self.line(id);
                    match values.len() {
                        0 => {}
                        1 => self.event(&format!("[\"x\",{line},{}]", values[0])),
                        _ => self.event(&format!("[\"x\",{line},[\"t\",[{}]]]", values.join(","))),
                    }
                }
            }
            "for_statement" | "for_in_statement" | "foreach_statement" => {
                self.event("[\"b\"]");
                if let Some((target, value)) = self.loop_binding(id) {
                    self.assignment_event(target, value, self.line(id), false);
                } else if let Some(header) = self.child_of_kind(id, "for_header") {
                    let inner = self.children(header);
                    if let Some(semi) = inner.iter().position(|&c| self.kind(c) == ";") {
                        // `for (i = length; …)`: an init that is not a
                        // declaration is an assignment, and the lexer files it
                        // as one. Only looking after the first `;` dropped the
                        // target and its value. The grammar wraps the init in
                        // an `expressions` node, so the assignment is one level
                        // down.
                        for &child in &inner[..semi] {
                            self.for_init(child);
                        }
                        let mut formed = Vec::new();
                        for &child in &inner[semi + 1..] {
                            if !self.is_layout(child) {
                                let value = self.form(child);
                                if value != "0" {
                                    let line = self.line(child);
                                    self.event(&format!("[\"x\",{line},{value}]"));
                                }
                                formed.push((child, value));
                            }
                        }
                        if self.is_js() {
                            if let Some(row) = self.js_for_header_row(id, &inner[..semi], &formed) {
                                self.event(&row);
                            }
                        }
                    }
                }
            }
            "while_statement" => {
                self.condition_before(id);
                self.event("[\"b\"]");
            }
            // `lock (obj) stmt`: evaluates the lock expression and opens a
            // block, like `while`, rather than walking the body via `lambda_calls`.
            "lock_statement" if self.language.name == "csharp" => self.cs_lock_statement(id),
            "try_statement" | "match_statement" | "do_statement" => self.event("[\"b\"]"),
            // `switch (x)` carries a condition the one-pass reader writes as an
            // expression on the header line; the clause events below are the
            // body. Reading the body alone dropped the scrutinee, which is a
            // fact the resolver keeps (a call in the test is a call).
            "switch_statement" => {
                self.condition_before(id);
                self.event("[\"b\"]");
            }
            // Scala's `try f() finally g()`: the clause's body is an expression,
            // not a block, so no statement walk reads it and `g()` was lost (the
            // try statement's value reads only its first child). A block body is
            // walked statement by statement and needs nothing here.
            "finally_clause" if self.language.name == "scala" => {
                let body = self.children(id).into_iter().find(|&child| self.kind(child) == "try_body");
                if let Some(inner) = body.and_then(|body| self.children(body).into_iter().find(|&child| !self.is_layout(child))) {
                    if self.kind(inner) != "block" {
                        self.form(inner);
                    }
                }
                self.event("[\"e\"]");
            }
            "catch_clause" | "finally_clause" | "except_clause" | "switch_case" | "case_clause" => {
                // `except ValueError:` names a type the one-pass reader files
                // as a value on the clause's line; the clause emits only its
                // terminator, so that name had no counterpart at all.
                // `except OSError as error:` binds a name, and the lexer
                // reads the clause as an assignment of the type to it.
                if kind == "catch_clause" {
                    if self.language.name == "csharp" {
                        let mut calls = Vec::new();
                        for child in self.children(id) {
                            if self.kind(child) != "block" {
                                self.lambda_calls(child, &mut calls);
                            }
                        }
                        for call in calls {
                            self.form(call);
                        }
                    }
                    // `catch (e)`: the lexer reads the caught binding as the
                    // clause's value. The binding sits inside a
                    // `catch_parameter`, so the name is one level down.
                    let mut names = Vec::new();
                    for child in self.children(id) {
                        names.extend(self.pattern_names(child));
                    }
                    if let Some(name) = names.into_iter().next() {
                        let line = self.line(id);
                        let mut text = format!("[\"x\",{line},[\"n\",");
                        push_string(&mut text, &name);
                        text.push_str("]]");
                        self.event(&text);
                    }
                }
                // `finally close()`: Scala's finally takes one expression, and
                // the grammar wraps it in a `try_body` that no arm forms, so the
                // call and its line were lost (akka: 3 call losses). A braced
                // body is a block the walk already reads.
                if kind == "finally_clause" && self.language.name == "scala" {
                    let body = self.children(id).into_iter().find(|&c| self.kind(c) == "try_body");
                    let expr = body.and_then(|body| self.children(body).into_iter().find(|&c| !self.is_layout(c)));
                    if let Some(expr) = expr.filter(|&c| !matches!(self.kind(c), "block" | "statement_block")) {
                        let form = self.form(expr);
                        if form != "0" {
                            let line = self.line(expr);
                            self.event(&format!("[\"x\",{line},{form}]"));
                        }
                    }
                }
                if kind == "except_clause" {
                    if let Some((targets, value)) = self.loop_binding(id) {
                        self.assignment_event(targets, value, self.line(id), false);
                        self.event("[\"e\"]");
                        return;
                    }
                    let mut parts = Vec::new();
                    for child in self.children(id) {
                        if self.is_layout(child) || matches!(self.kind(child), "except" | ":") {
                            continue;
                        }
                        if matches!(self.kind(child), "block" | "statement_block") {
                            break;
                        }
                        let form = self.form(child);
                        if form != "0" {
                            parts.push(form);
                        }
                    }
                    if !parts.is_empty() {
                        let line = self.line(id);
                        self.event(&format!("[\"x\",{line},[\"m\",[{}]]]", parts.join(",")));
                    }
                }
                self.event("[\"e\"]")
            }
            _ => {}
        }
    }

    pub(crate) fn leave(&mut self, id: u32) {
        let kind = self.kind(id);
        // The alias's own frame is open until the end of `leave`, so its right
        // hand side is recorded on the alias symbol, not on the module.
        if kind == "type_alias_declaration" && self.facts.tag == "TS" {
            let children = self.children(id);
            if let Some(at) = children.iter().position(|&child| self.kind(child) == "=") {
                for &child in &children[at + 1..] {
                    self.record_type_names(child);
                }
            }
        }
        if kind == "export_statement" {
            self.export_depth = self.export_depth.saturating_sub(1);
        }
        if matches!(self.kinds.family, Family::Go | Family::Java) {
            if self.frame().node == id {
                let frame = self.stack.pop().expect("a frame to pop");
                if let Some(index) = frame.defines {
                    self.facts.symbols[index].end_line = self.end_line(id);
                }
            }
            return;
        }
        // `(a) => f(a)`: the body is an expression, not a block, so nothing in
        // the walk below would read it. It is this function's return value.
        if kind == "arrow_function" && self.frame().node == id {
            if let Some(&body) = self.children(id).last() {
                if !matches!(self.kind(body), "statement_block" | "block") {
                    let line = self.line(id);
                    let value = self.form(body);
                    self.event(&format!("[\"r\",{line},{value}]"));
                }
            }
        }
        if self.is_rust() {
            self.leave_rust(id);
        }
        if matches!(
            kind,
            "if_statement"
                | "guard_statement"
                | "for_statement"
                | "for_in_statement"
                | "foreach_statement"
                | "while_statement"
                | "lock_statement"
                | "do_statement"
                | "try_statement"
                | "switch_statement"
                | "match_statement"
                | "with_statement"
        ) {
            self.event("[\"j\"]");
            if kind == "do_statement" {
                if let Some(cond) = self
                    .children(id)
                    .into_iter()
                    .rev()
                    .find(|&c| !self.is_layout(c) && !matches!(self.kind(c), "statement_block" | "block"))
                {
                    let value = self.form(cond);
                    if value != "0" {
                        let line = self.line(cond);
                        self.event(&format!("[\"x\",{line},{value}]"));
                    }
                }
            }
        }
        if self.frame().node != id {
            return;
        }
        let frame = self.stack.pop().expect("a frame to pop");
        if let Some(index) = frame.defines {
            self.facts.symbols[index].end_line = self.end_line(id);
        }
    }

    pub(crate) fn is_js(&self) -> bool {
        self.kinds.family == Family::Js
    }


    /// `true` for Kotlin: it is the only grammar here whose imports table
    /// carries the package clause, and the walk needs to know before it reads
    /// `property_declaration`, which Swift also uses.
    /// The ObjC method declarations the CST could not hold: a line that opens
    /// with `-` or `+` and is a declaration (no body) is read as `x` with its
    /// words, and only where no other reader wrote an event.
    fn objc_method_lines(&mut self) {
        // A tree with an unbalanced end can leave the walk with no frame, and
        // an event needs one to belong to: the module's own frame is restored
        // for the pass and dropped again after it.
        let restored = self.stack.is_empty();
        if restored {
            self.stack.push(Frame {
                node: 0,
                symbol: 0,
                class: String::new(),
                receiver: String::new(),
                container: false,
                defines: None,
            });
        }
        let mut taken: Vec<u32> = Vec::new();
        for symbol in &self.facts.symbols {
            let text = &symbol.events;
            for marker in ["[\"x\",", "[\"a\","] {
                let mut at = 0;
                while let Some(found) = text[at..].find(marker) {
                    let start = at + found + marker.len();
                    let digits: String = text[start..].chars().take_while(|ch| ch.is_ascii_digit()).collect();
                    if let Ok(line) = digits.parse::<u32>() {
                        taken.push(line);
                    }
                    at = start;
                }
            }
        }
        let count = self.line_starts.len();
        for index in 0..count {
            let start = self.line_starts[index] as usize;
            let end = self.line_starts.get(index + 1).map(|&at| at as usize).unwrap_or(self.src.len());
            let line = index as u32 + 1;
            if taken.contains(&line) {
                continue;
            }
            let text = String::from_utf8_lossy(&self.src[start..end]);
            let trimmed = text.trim();
            // `@import Foundation;`: a module import is one statement to the
            // lexer - the keyword and the module - and the grammar gives it no
            // node at all, so every one in every header was a loss.
            if let Some(rest) = trimmed.strip_prefix("@import") {
                let module = rest.trim().trim_end_matches(';').trim();
                if !module.is_empty() {
                    let mut value = String::from("[\"m\",[[\"n\",\"import\"],[\"n\",");
                    push_string(&mut value, module);
                    value.push_str("]]]");
                    self.lexer_event(b'x', line, &[], &value, false);
                }
                continue;
            }
            // `@class A, B;` / `@synthesize window = _window;`: forward and
            // synthesized declarations are one statement to the lexer, and the
            // grammar has no node for either.
            for (prefix, keyword) in [("@class", "class"), ("@synthesize", "synthesize")] {
                let Some(rest) = trimmed.strip_prefix(prefix) else { continue };
                let names: Vec<String> = rest
                    .trim()
                    .trim_end_matches(';')
                    .split(',')
                    .map(|part| part.split('=').next().unwrap_or("").trim().to_string())
                    .filter(|name| !name.is_empty())
                    // `RACSequence<__covariant ValueType>` is a class name and
                    // the type parameters it forwards, which the one-pass reader
                    // files as three names in a row. Kept whole, the recorded
                    // name held the angle brackets and no row matched.
                    .flat_map(|name| {
                        let mut parts = vec![name.clone()];
                        if let Some(open) = name.find('<') {
                            let base = name[..open].trim().to_string();
                            let inner = name[open + 1..].trim_end_matches('>');
                            parts = vec![base];
                            parts.extend(
                                inner
                                    .split(',')
                                    // `__covariant ValueType` is two names to the
                                    // one-pass reader: the variance word and the
                                    // parameter, written with a space between.
                                    .flat_map(|part| part.split_whitespace().map(str::to_string))
                                    .filter(|part| !part.is_empty()),
                            );
                        }
                        parts
                    })
                    .collect();
                if names.is_empty() {
                    break;
                }
                let name_form = |text: &str| {
                    let mut form = String::from("[\"n\",");
                    push_string(&mut form, text);
                    form.push(']');
                    form
                };
                let mut parts: Vec<String> = Vec::new();
                if names.len() > 1 {
                    parts.push(format!("[\"m\",[{}]]", [name_form(keyword), name_form(&names[0])].join(",")));
                    for name in &names[1..] {
                        parts.push(name_form(name));
                    }
                } else {
                    parts.push(format!(
                        "[\"m\",[{}]]",
                        [name_form(keyword), name_form(&names[0])].join(",")
                    ));
                }
                let value = if parts.len() > 1 {
                    format!("[\"t\",[{}]]", parts.join(","))
                } else {
                    parts.pop().unwrap()
                };
                self.lexer_event(b'x', line, &[], &value, false);
                break;
            }
            if trimmed.starts_with("@class") || trimmed.starts_with("@synthesize") {
                continue;
            }
            // `@property (nonatomic, readonly, getter=isWindow) BOOL isWindow;`:
            // the grammar hands many of these back as macro calls, so the arm
            // never fires and the line lost the call the lexer writes. Read from
            // the line: the attribute list is the call's arguments (an
            // assignment attribute is a keyword argument) and the type and name
            // follow it.
            if let Some(rest) = trimmed.strip_prefix("@property") {
                let rest = rest.trim();
                let mut attributes: Vec<String> = Vec::new();
                let mut after = rest;
                if let Some(open) = rest.find('(') {
                    if let Some(close) = rest[open..].find(')') {
                        let inside = &rest[open + 1..open + close];
                        for item in inside.split(',') {
                            let item = item.trim();
                            if item.is_empty() {
                                continue;
                            }
                            match item.find('=') {
                                Some(at) => {
                                    let key = item[..at].trim();
                                    let value = item[at + 1..].trim();
                                    let mut form = String::from("[\"k\",");
                                    push_string(&mut form, key);
                                    form.push_str(",[\"n\",");
                                    push_string(&mut form, value);
                                    form.push_str("]]");
                                    attributes.push(form);
                                }
                                None => {
                                    let mut form = String::from("[\"n\",");
                                    push_string(&mut form, item);
                                    form.push(']');
                                    attributes.push(form);
                                }
                            }
                        }
                        after = &rest[open + close + 1..];
                    }
                }
                let mut words: Vec<String> = Vec::new();
                let mut word = String::new();
                for ch in after.chars() {
                    if ch.is_alphanumeric() || ch == '_' {
                        word.push(ch);
                    } else if !word.is_empty() {
                        words.push(std::mem::take(&mut word));
                    }
                }
                if !word.is_empty() {
                    words.push(word);
                }
                if !words.is_empty() {
                    let index = self.push_call("property".to_string(), line);
                    let call = format!("[\"c\",{index},0,[{}]]", attributes.join(","));
                    let mut parts = vec![call];
                    for word in &words {
                        let mut form = String::from("[\"n\",");
                        push_string(&mut form, word);
                        form.push(']');
                        parts.push(form);
                    }
                    let value = format!("[\"m\",[{}]]", parts.join(","));
                    self.lexer_event(b'x', line, &[], &value, false);
                }
                continue;
            }
            let mut chars = trimmed.chars();
            let sign = match chars.next() {
                Some(ch @ ('-' | '+')) => ch,
                _ => continue,
            };
            let _ = sign;
            match chars.next() {
                Some(' ') | Some('(') => {}
                _ => continue,
            }
            // `+ (UIColor *)colorWithHue:(CGFloat)hue` continued over four
            // lines is one declaration to the one-pass reader, which writes it
            // once on the line it starts. Read one line at a time, a declaration
            // that wraps could never end in `;` on its first line and was
            // dropped - 3 call losses on the corpus, each a whole file.
            let mut declaration = trimmed.to_string();
            let mut next = index + 1;
            while !declaration.trim_end().ends_with(';')
                && !declaration.contains('{')
                && !declaration.contains('}')
                && next < count
                && declaration.len() < 4000
            {
                let start = self.line_starts[next] as usize;
                let end = self.line_starts.get(next + 1).map(|&at| at as usize).unwrap_or(self.src.len());
                let more = String::from_utf8_lossy(&self.src[start..end]).trim().to_string();
                next += 1;
                if more.is_empty() {
                    continue;
                }
                declaration.push(' ');
                declaration.push_str(&more);
            }
            if !declaration.trim_end().ends_with(';') {
                continue;
            }
            // A parenthesised type is a name only while it stays one word:
            // `(UIControlState)state` is two names, and the one-pass reader
            // flattens it, but `(nullable UIImage *)image` is a call over the
            // words inside the parens. Read as one flat word list, every
            // nullability-qualified parameter disagreed with the lexer and took
            // its whole file down with it.
            let mut pieces: Vec<(bool, Vec<String>)> = Vec::new();
            let mut word = String::new();
            let mut depth = 0usize;
            let mut group: Vec<String> = Vec::new();
            // A block-typed parameter is a callee to the one-pass reader: it
            // writes an anonymous call for `success:(void (^)(…))success`, and
            // although the guard excuses the call as an artefact, the choice
            // between the two records weighs it. Without it every header that
            // takes a completion block lost the file to the lexer on count.
            let mut blocks = 0usize;
            let mut caret = false;
            for ch in declaration.chars() {
                if ch.is_alphanumeric() || ch == '_' {
                    word.push(ch);
                    continue;
                }
                // A nested paren is where the lexer stops reading the outer
                // group: `(nullable void (^)(NSURLRequest *request))` is one
                // merge of `nullable` and `void`, and the block's own parameters
                // are not part of it. Words past the first nested '(' are
                // therefore dropped, not folded in.
                if !word.is_empty() {
                    let done = std::mem::take(&mut word);
                    if depth == 1 {
                        group.push(done);
                    } else if depth == 0 {
                        pieces.push((false, vec![done]));
                    }
                }
                match ch {
                    '(' => {
                        depth += 1;
                        if depth == 1 {
                            group.clear();
                            caret = false;
                        }
                    }
                    '^' => {
                        if depth > 0 {
                            caret = true;
                        }
                    }
                    ')' => {
                        if depth == 1 {
                            if caret {
                                blocks += 1;
                            }
                            pieces.push((true, std::mem::take(&mut group)));
                        }
                        depth = depth.saturating_sub(1);
                    }
                    _ => {}
                }
            }
            if !word.is_empty() {
                if depth == 1 {
                    group.push(word);
                } else if depth == 0 {
                    pieces.push((false, vec![word]));
                }
            }
            if depth > 0 && !group.is_empty() {
                pieces.push((true, group));
            }
            let words: usize = pieces.iter().map(|(_, names)| names.len()).sum();
            if words < 2 {
                continue;
            }
            let name_form = |text: &str| {
                let mut form = String::from("[\"n\",");
                push_string(&mut form, text);
                form.push(']');
                form
            };
            let mut parts: Vec<String> = Vec::new();
            for (is_group, names) in &pieces {
                if *is_group && names.len() > 1 {
                    let inner: Vec<String> = names
                        .iter()
                        .map(|name| {
                            if name == "void" {
                                "0".to_string()
                            } else {
                                name_form(name)
                            }
                        })
                        .collect();
                    parts.push(format!("[\"m\",[{}]]", inner.join(",")));
                    continue;
                }
                for name in names {
                    if name == "void" {
                        parts.push("0".to_string());
                        continue;
                    }
                    parts.push(name_form(name));
                }
            }
            for _ in 0..blocks {
                self.push_call(".call".to_string(), line);
            }
            let value = format!("[\"m\",[{}]]", parts.join(","));
            self.lexer_event(b'x', line, &[], &value, false);
        }
        if restored {
            self.stack.pop();
        }
    }

    /// Emit the statement event for a C# expression-bodied member (`=> expr;`).
    /// The one-pass reader drops everything before `=>` and records only the
    /// body expression on the member's starting line, rather than the header.
    pub(crate) fn cs_arrow_body(&mut self, id: u32, line: u32) -> bool {
        let children = self.children(id);
        let Some(at) = children.iter().position(|&child| self.kind(child) == "=>") else {
            return false;
        };
        let Some(&value) = children[at + 1..]
            .iter()
            .find(|&&child| !self.is_layout(child) && self.kind(child) != ";")
        else {
            return true;
        };
        match self.kind(value) {
            "assignment_expression" => self.assignment_at(value, false, line),
            "augmented_assignment_expression" | "compound_assignment_expr" => {
                self.assignment_at(value, true, line);
            }
            _ => {
                let form = self.form(value);
                if form != "0" {
                    self.event(&format!("[\"x\",{line},{form}]"));
                }
            }
        }
        true
    }

    /// The expression a member writes after `=>`: the last child that is not
    /// part of the member's own header (modifiers, type, name, parameter list,
    /// constraints) and not layout. A member with no body has no such child, so
    /// `void Run();` yields nothing.
    pub(crate) fn cs_expression_body(&self, id: u32) -> Option<u32> {
        self.children(id).into_iter().rev().find(|&child| {
            !self.is_layout(child)
                && !matches!(
                    self.kind(child),
                    "modifiers" | "identifier" | "predefined_type" | "generic_name" | "generic_type"
                        | "nullable_type" | "array_type" | "qualified_type" | "builtin_type"
                        | "formal_parameters" | "parameter_list" | "type_parameters"
                        | "type_parameter_constraints" | "block" | ";"
                        | "get" | "set" | "init" | "add" | "remove"
                )
        })
    }

    pub(crate) fn is_kotlin(&self) -> bool {
        self.kinds.imports.iter().any(|kind| *kind == "package_header")
    }

    /// The path a language's own reader gives a node, or `None` when the shared
    /// arms of `path_of` already name it. The dispatch lives here, in the module
    /// the readers sit under, so a shared reader never has to name a language.
    pub(crate) fn language_path(&self, id: u32) -> Option<String> {
        if self.is_kotlin() {
            return self.kotlin_path(id);
        }
        None
    }

    /// The form a language's own reader gives a node, or `None` when the shared
    /// arms of `form` already read it. The dispatch lives here, in the module
    /// the readers sit under, so a shared reader never has to name a language.
    pub(crate) fn language_form(&mut self, id: u32) -> Option<String> {
        if self.language.name == "csharp" {
            return self.csharp_form(id);
        }
        if self.language.name == "swift" {
            return self.swift_form(id);
        }
        if self.language.name == "scala" {
            return self.scala_form(id);
        }
        if self.facts.tag == "PHP" {
            return self.php_form(id);
        }
        if self.is_kotlin() {
            return self.kotlin_form(id);
        }
        None
    }

    /// `true` for Rust: `impl` names itself from its type, `use` is a path
    /// import, and the flow events are expressions, not statements.
    pub(crate) fn is_rust(&self) -> bool {
        self.kinds.family == Family::Rust
    }

    /// The path segment a language's own reader gives a node, or `None` when
    /// the shared arms of `decl_path_seg` already name it. The dispatch lives
    /// here, in the module the readers sit under, so a shared reader never has
    /// to name a language.
    pub(crate) fn language_path_segment(&self, id: u32, root: bool) -> Option<String> {
        if self.language.name == "java" {
            return self.java_path_segment(id, root);
        }
        None
    }

    /// Whether a language reads an assignment in an argument list as its
    /// keyword form. The dispatch lives here for the same reason.
    pub(crate) fn language_keyword_argument(&self, id: u32) -> bool {
        if self.kinds.family == Family::Java {
            return self.java_keyword_argument(id);
        }
        false
    }

    // -- definitions --------------------------------------------------------



    /// `<Foo />`, `<Foo.Bar />` and `<Foo onClick={handler} />`: the element
    /// name is a reference to the component, and a value in an attribute or a
    /// child expression is a reference to what it passes. The walk records
    /// calls alone, so a component or a handler used as a value had no fact at
    /// all. Lowercase names are HTML tags, not components. The closing tag
    /// names the same component and is not counted twice.
    pub(crate) fn jsx_references(&mut self, id: u32) {
        let mut opening = false;
        let mut named = false;
        for child in self.children(id) {
            let kind = self.kind(child);
            match kind {
                "jsx_tag_open" => {
                    opening = true;
                    continue;
                }
                "jsx_self_closing" => break,
                "jsx_tag_end" => {
                    opening = false;
                    continue;
                }
                _ => {}
            }
            if opening {
                if !named
                    && matches!(kind, "jsx_element_name" | "jsx_identifier" | "nested_identifier" | "jsx_namespace_name")
                {
                    named = true;
                    let text = self.text_string(child);
                    let head = text.split(['.', ':']).next().unwrap_or("");
                    // A single lowercase name is an HTML tag; a dotted name is
                    // a member expression (`<ns.Foo />`, `<Foo.bar />`).
                    let dotted = text.contains('.');
                    if !text.contains(':') && (dotted || head.chars().next().is_some_and(|ch| ch.is_ascii_uppercase())) {
                        let line = self.line(child);
                        // `<Foo.bar />`: the member is the element, and an
                        // uppercase head is the component it belongs to, so
                        // both are references. A lowercase head is a namespace
                        // (`<ns.Foo />`) and names no component by itself.
                        if let Some((owner, _)) = text.split_once('.') {
                            if owner.chars().next().is_some_and(|ch| ch.is_ascii_uppercase()) {
                                self.push_call(owner.to_string(), line);
                            }
                        }
                        self.push_call(text, line);
                    }
                    continue;
                }
                if matches!(kind, "jsx_attribute" | "jsx_spread_attribute") {
                    self.jsx_attribute_references(child);
                }
            } else if kind == "jsx_expression" {
                self.jsx_expression_references(child);
            }
        }
    }

    /// The values an attribute holds: `{handler}`, `{...props}`,
    /// `{x as T}` (x is a value, T a type) and `{...{ onClick: handler }}`.
    fn jsx_attribute_references(&mut self, id: u32) {
        for child in self.children(id) {
            match self.kind(child) {
                "jsx_expression" => self.jsx_expression_references(child),
                "jsx_attribute_value" => {
                    for inner in self.children(child) {
                        if self.kind(inner) == "jsx_expression" {
                            self.jsx_expression_references(inner);
                        }
                    }
                }
                "jsx_expr_open" | "jsx_expr_close" | "=" | "..." => {}
                _ => self.jsx_value_references(child),
            }
        }
    }

    /// A `{…}` written as an attribute value or between tags.
    fn jsx_expression_references(&mut self, id: u32) {
        for child in self.children(id) {
            if matches!(self.kind(child), "jsx_expr_open" | "jsx_expr_close") {
                continue;
            }
            self.jsx_value_references(child);
        }
    }

    /// The names an expression reads as values. Type positions (`x as T`) and
    /// binding positions (object keys, function parameters) are not reads:
    /// only the names a program evaluates are recorded.
    fn jsx_value_references(&mut self, id: u32) {
        let kind = self.kind(id);
        if matches!(kind, "identifier" | "member_expression" | "nested_identifier" | "property_identifier") {
            let path = self.path_of(id);
            if !path.is_empty() && !path.starts_with('.') {
                let line = self.line(id);
                self.push_call(path, line);
            }
            return;
        }
        match kind {
            // `x as T`: the left side is the value, the right side a type.
            "as_expression" | "satisfies_expression" => {
                let children = self.children(id);
                if let Some(at) = children.iter().position(|&child| matches!(self.kind(child), "as" | "satisfies")) {
                    for &child in &children[..at] {
                        self.jsx_value_references(child);
                    }
                }
            }
            // An object literal in a spread: its keys are names, its values
            // are reads.
            "object" => {
                for child in self.children(id) {
                    if self.kind(child) != "pair" {
                        continue;
                    }
                    let pair = self.children(child);
                    if let Some(at) = pair.iter().position(|&part| self.kind(part) == ":") {
                        for &value in &pair[at + 1..] {
                            self.jsx_value_references(value);
                        }
                    }
                }
            }
            // `cond && <Bar />`, `(a || b)`, `a ? b : c`: the operands are
            // values. A nested JSX element is visited by its own arm.
            "binary_expression" | "parenthesized_expression" | "ternary_expression" | "sequence_expression" => {
                for child in self.children(id) {
                    if !self.is_layout(child) {
                        self.jsx_value_references(child);
                    }
                }
            }
            "array" => {
                for child in self.children(id) {
                    if !self.is_layout(child) && !matches!(self.kind(child), "[" | "]" | ",") {
                        self.jsx_value_references(child);
                    }
                }
            }
            _ => {}
        }
    }

    /// The type names under `id`, in source order and deduplicated: a
    /// `type_identifier` is a named type, while a `type_parameter`'s own name
    /// is a declaration and only its constraint is read.
    fn type_names(&mut self, id: u32, out: &mut Vec<String>) {
        for child in self.children(id) {
            match self.kind(child) {
                "type_identifier" | "identifier" | "nested_type_identifier" | "qualified_name" => {
                    if self.declared_variants.contains(&child) {
                        continue;
                    }
                    let name = self.text_string(child).trim().to_string();
                    if !name.is_empty() && !out.contains(&name) {
                        out.push(name);
                    }
                }
                // `T extends Base`: T is declared here, Base is referenced.
                "type_parameter" => {
                    let children = self.children(child);
                    if let Some(at) = children.iter().position(|&node| matches!(self.kind(node), "extends" | "constraint")) {
                        for &node in &children[at + 1..] {
                            self.type_names(node, out);
                        }
                    }
                }
                _ => self.type_names(child, out),
            }
        }
    }

    /// Record the type names of a type position on the enclosing symbol as its
    /// bases: a type reference is not a call, so a value symbol is never made
    /// to look called by `let x: Foo` or `T extends Base`.
    fn record_type_names(&mut self, id: u32) {
        let mut names = Vec::new();
        self.type_names(id, &mut names);
        if names.is_empty() {
            return;
        }
        let frame = self.frame();
        let symbol = frame.defines.unwrap_or(frame.symbol);
        let bases = &mut self.facts.symbols[symbol].bases;
        for name in names {
            if !bases.contains(&name) {
                bases.push(name);
            }
        }
    }

    pub(crate) fn open_definition(&mut self, id: u32, def: &Def) {
        let line = self.line(id);
        // The name a definition introduces is not a reference to itself. The
        // Go exported-name rule below reads every capitalized name, so the
        // declaration's own must be marked here.
        if let Some(&named) = self.children(id).iter().find(|&&child| def.name.contains(&self.kind(child))) {
            self.declared_variants.insert(named);
        }
        if def.container {
            // `const B = class extends Array {}`: an anonymous class takes the
            // binding's name, the same way a named function expression does.
            let name = self
                .def_name(id, def)
                .or_else(|| {
                    let at = self.bound.iter().position(|(node, _)| *node == id)?;
                    Some(self.bound.remove(at).1)
                })
                .unwrap_or_default();
            if name.is_empty() {
                return;
            }
            let bases = self.bases(id);
            let visibility = self.visibility(id, &name, "");
            let annotations = self.take_annotations(id);
            // TypeScript declaration merging: a second `interface A` (or a
            // namespace beside it) is the same symbol, and its members and
            // bases join the first.
            let existing = if self.facts.tag == "TS" {
                self.facts
                    .symbols
                    .iter()
                    .position(|symbol| symbol.name == name && symbol.owner.is_empty() && symbol.kind == KIND_CLASS)
            } else {
                None
            };
            let index = existing.unwrap_or_else(|| self.add_symbol(name.clone(), String::new(), KIND_CLASS, line, Vec::new()));
            {
                let symbol = &mut self.facts.symbols[index];
                for base in bases {
                    if !symbol.bases.contains(&base) {
                        symbol.bases.push(base);
                    }
                }
                if symbol.visibility == VIS_PRIVATE {
                    symbol.visibility = visibility;
                }
                symbol.annotations.extend(annotations);
            }
            // A class body writes onto the enclosing symbol; only its methods
            // take the class name as an owner.
            let symbol = self.frame().symbol;
            self.stack.push(Frame { node: id, symbol, class: name, receiver: String::new(), container: true, defines: Some(index) });
            // Java: when an annotation sits in front of it the lexer does not
            // see a class and reads the header as an expression statement.
            if self.kinds.family == Family::Java {
                self.java_header_event(id);
            }
            // C# and the brace languages beside it: `public enum ExclusionFilters`
            // is a statement to the lexer, and the tree wrote only the symbol, so
            // the header event had no counterpart on nearly every file.
            if matches!(self.language.name, "csharp" | "kotlin" | "scala" | "swift" | "objc") {
                self.java_header_event(id);
            }
            return;
        }
        // A TypeScript overload signature declares no value of its own: the
        // implementation is the symbol, and a signature with no body and no
        // `declare` is not a value either.
        if self.facts.tag == "TS" && def.kind == "function_declaration" {
            let body = self.children(id).iter().any(|&child| matches!(self.kind(child), "statement_block"));
            let ambient = self.line_text(line).is_some_and(|text| text.contains("declare "));
            if !body && !ambient {
                return;
            }
        }
        // A computed property name on a method (`[expr]() {}`) is evaluated in
        // the enclosing scope when the class or object is defined, not inside
        // the method's own frame.
        if let Some(computed) = self.child_of_kind(id, "computed_property_name") {
            for child in self.children(computed) {
                if !self.is_layout(child) {
                    let value = self.form(child);
                    if value != "0" {
                        let at = self.line(child);
                        self.event(&format!("[\"x\",{at},{value}]"));
                    }
                }
            }
        }
        let named = self
            .def_name(id, def)
            .or_else(|| {
                let at = self.bound.iter().position(|(node, _)| *node == id)?;
                Some(self.bound.remove(at).1)
            });
        let name = named.unwrap_or_else(|| {
            // Scala's secondary constructor `def this(...) = this(...)`: the
            // grammar cannot name the `this` keyword, but the lexer opens a
            // function symbol under it. Name it from the source line.
            if self.language.name == "scala" && self.scala_source_line(line).contains("def this") {
                "this".to_string()
            } else {
                format!("<anonymous>@{line}")
            }
        });
        let owner = if self.frame().container { self.frame().class.clone() } else { String::new() };
        // Go: a method's receiver decides its owner, and the receiver's name is
        // what the lexer spells `self` for inside the body.
        let (receiver, receiver_owner) = if def.receiver {
            def.params
                .map(|kind| self.nth_child_of_kind(id, kind, 0))
                .flatten()
                .map(|list| self.go_receiver(list))
                .unwrap_or_default()
        } else {
            (String::new(), String::new())
        };
        let owner = if receiver_owner.is_empty() { owner } else { receiver_owner };
        let param_list = def.params.map(|kind| self.nth_child_of_kind(id, kind, def.params_nth as usize)).flatten();
        let mut params = param_list.map(|node| self.params(id, node)).unwrap_or_default();
        // A parameter's declared type is a variable binding the body can call
        // methods on (`place.getCategory()` in `fun use(place: Place)`). The
        // type was parsed and then dropped, so every call through a typed
        // parameter stayed unresolved and its callee looked unused.
        if let Some(list) = param_list {
            let typed = self.param_types(list);
            self.facts.vars.extend(typed);
        }
        // `x = lambda k: f(k)`: the lambda's own parameter list is where the
        // names are, since this binding carries no `parameters` rule.
        if params.is_empty() {
            if let Some(list) = self.child_of_kind(id, "lambda_parameters") {
                params = self.params(id, list);
            }
        }
        if params.first().is_some_and(|first| matches!(first.as_str(), "self" | "cls" | "this")) {
            params.remove(0);
        }
        let visibility = self.visibility(id, &name, &owner);
        let annotations = self.take_annotations(id);
        let index = self.add_symbol(name, owner.clone(), KIND_FUNCTION, line, params);
        self.facts.symbols[index].visibility = visibility;
        self.facts.symbols[index].annotations = annotations;
        self.stack.push(Frame { node: id, symbol: index, class: owner, receiver, container: false, defines: Some(index) });
        // A binding whose body is a lambda (`x = lambda k: f(k)`) is a
        // definition the grammar writes as one node: nothing else in the walk
        // reads that lambda, so its body is read here, as this symbol's return.
        if let Some(lambda) = self.child_of_kind(id, "lambda") {
            if let Some(body) = self.children(lambda).into_iter().rev().find(|&child| !self.is_layout(child)) {
                let at = self.line(lambda);
                let value = self.form(body);
                if value != "0" {
                    self.event(&format!("[\"r\",{at},{value}]"));
                }
            }
        }
    }

    /// `fun f(): T = expr`: an expression body is this function's return
    /// value, which the lexer writes as an `r` event. A block body states its
    /// own statements, so it is not read again here.
    fn function_body(&mut self, id: u32) {
        let Some(body) = self
            .children(id)
            .into_iter()
            .find(|&child| !self.is_layout(child) && !matches!(self.kind(child), "block" | "statement_block"))
        else {
            return;
        };
        let line = self.line(body);
        let value = self.form(body);
        self.event(&format!("[\"r\",{line},{value}]"));
    }

    /// The name a definition node carries, if any.
    pub(crate) fn def_name(&self, id: u32, def: &Def) -> Option<String> {
        // Rust: a function named with a weak keyword (`fn union`,
        // `fn default`) has no identifier node — the grammar reads the word as
        // the keyword it is elsewhere — and the generic lookup then fell
        // through to the return type, naming the method `bool`. The name is
        // the leaf right after `fn`.
        if self.kinds.family == Family::Rust && matches!(def.kind, "function_item" | "function_signature_item") {
            let children = self.children(id);
            if let Some(at) = children.iter().position(|&child| self.text_string(child) == "fn") {
                if let Some(&name) = children.get(at + 1) {
                    let text = self.text_string(name);
                    if !text.is_empty() && !text.contains('(') && !text.contains(' ') {
                        return Some(text);
                    }
                }
            }
        }
        if def.name_last {
            // Java writes the return type before the name: `Item find(int id)`.
            let children = self.children(id);
            // Java's contextual keywords (`open`, `module`, `record`, `sealed`,
            // `permits`, `to`, `exports`, `with`) are legal method names, but the
            // grammar gives the word its own anonymous token rather than an
            // identifier, so no identifier child exists for them. The name is
            // then the leaf right before the parameter list — and it is the name
            // even when the return type is an identifier, which is why
            // `public TestCompiler with(…)` was named after its return type
            // (`TestCompiler`) and the method itself left the record.
            if self.kinds.family == Family::Java {
                if let Some(params) = def.params {
                    if let Some(at) = children.iter().position(|&child| self.kind(child) == params) {
                        if let Some(&name) = at.checked_sub(1).and_then(|at| children.get(at)) {
                            let text = self.text_string(name);
                            if self.node(name).first_child == NONE
                                && !text.is_empty()
                                && text.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '$')
                            {
                                return Some(text);
                            }
                        }
                    }
                }
            }
            if let Some(node) = children.iter().copied().filter(|&child| def.name.contains(&self.kind(child))).next_back() {
                return Some(self.text_string(node));
            }
            return None;
        }
        if let Some(node) = def.name.iter().find_map(|kind| self.child_of_kind(id, *kind)) {
            let text = self.text_string(node);
            // `fun A.B.load()`: a Kotlin extension's head is its receiver and
            // its name, and the name is the last segment — the lexer files the
            // symbol under that alone.
            if self.facts.tag == "ERL" && self.kind(node) == "function_head" {
                if let Some(name) = self.child_of_kind(node, "function_name") {
                    return Some(self.text_string(name));
                }
            }
            if self.facts.tag == "KT" && self.kind(node) == "function_head" {
                if let Some((_, name)) = text.rsplit_once('.') {
                    return Some(name.to_string());
                }
            }
            if self.facts.tag == "LUA" && self.kind(node) == "function_name" {
                if let Some((_, name)) = text.rsplit_once(|c| c == '.' || c == ':') {
                    return Some(name.to_string());
                }
            }
            return Some(text);
        }
        // A function or method called `get` or `set` reads as the modifier that
        // introduces an accessor, so the grammar gives the name that anonymous
        // token rather than an identifier: `function set(a) {}` and
        // `class A { set(v) {} }` both came out unnamed while `setter` did not.
        // The name is then the leaf just before the parameter list — but only
        // that leaf: `const readBlob = async function* (blob) {}` puts a `*`
        // and the `function` keyword there, and naming the definition after
        // either one hides the assignment name that used to fill it.
        //
        // `class is extends Ye{…}` and `class as{…}` (minified bundles): a
        // class named with a word TypeScript reserves has that keyword as its
        // kind, so no identifier child exists and the class left the record.
        // The name is the word leaf right after `class`, unless the class is
        // anonymous and that word is its heritage clause.
        if self.is_js() && matches!(def.kind, "class_declaration" | "class") {
            let children = self.children(id);
            let at = children.iter().position(|&child| self.kind(child) == "class")?;
            let name = *children.get(at + 1)?;
            let text = self.text_string(name);
            let word = text.bytes().next().is_some_and(|b| b.is_ascii_alphabetic() || matches!(b, b'_' | b'$'))
                && text.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'$'));
            return (self.node(name).first_child == NONE && word && !matches!(text.as_str(), "extends" | "implements"))
                .then_some(text);
        }
        if !matches!(
            def.kind,
            "method_definition"
                | "function_declaration"
                | "generator_function_declaration"
                | "function_expression"
        ) {
            return None;
        }
        let params = def.params?;
        let children = self.children(id);
        let at = children.iter().position(|&child| self.kind(child) == params)?;
        let mut name = *children.get(at.checked_sub(1)?)?;
        // `get`, `set` and `async` ARE the name here; the words to step over are
        // the ones the grammar writes between a declaration and its parameters.
        if matches!(self.text_string(name).as_str(), "*" | "function" | "static") {
            let before = *children.get(at.checked_sub(2)?)?;
            if matches!(self.text_string(before).as_str(), "function" | "async") {
                return None;
            }
            name = before;
        }
        if self.node(name).first_child != NONE {
            return None;
        }
        let text = self.text_string(name);
        (!text.is_empty()).then_some(text)
    }

    /// Whether a declaration is exported API rather than a file-local name.
    /// The fact is conservative: a language whose marker this walk does not
    /// recognize stays private, so a dead symbol can never become live by
    /// accident.
    fn visibility(&self, id: u32, name: &str, owner: &str) -> u8 {
        match self.facts.tag.as_str() {
            // Dart privacy is the leading underscore, on the member and on
            // the type that owns it; everything else is library API.
            "DART" => {
                let owner_private = owner.split('.').any(|part| part.starts_with('_'));
                if name.starts_with('_') || owner_private { VIS_PRIVATE } else { VIS_PUBLIC }
            }
            "RS" => {
                let public = self
                    .child_of_kind(id, "visibility_modifier")
                    .is_some_and(|vis| self.text_string(vis).trim() == "pub");
                if public { VIS_PUBLIC } else { VIS_PRIVATE }
            }
            // Swift's default is internal: only an explicit public/open
            // modifier exports the declaration.
            "SWIFT" => {
                let public = self
                    .child_of_kind(id, "declaration_modifiers")
                    .is_some_and(|mods| self.subtree_has_word(mods, &["public", "open"]));
                if public { VIS_PUBLIC } else { VIS_PRIVATE }
            }
            // `declare function f(): void` is ambient API: it has no body and
            // exists for other files to call, so it is exported even without an
            // `export` keyword (every .d.ts declaration is written this way).
            "JS" | "TS" => {
                let ambient = self.line_text(self.line(id)).is_some_and(|text| text.trim_start().starts_with("declare "));
                if self.export_depth > 0 || ambient { VIS_PUBLIC } else { VIS_PRIVATE }
            }
            _ => VIS_PRIVATE,
        }
    }

    /// The references an `export` statement writes: `export { foo }` names
    /// `foo`, and `export default { foo }` is the same object table as
    /// `module.exports = { foo }`.
    fn record_export_statement(&mut self, id: u32) {
        if !self.is_js() {
            return;
        }
        let children = self.children(id);
        // `export * as ns from './m'`: the namespace alias is the exported
        // name, and the import row is a plain `* as ns` binding.
        if children.iter().any(|&child| self.kind(child) == "*") {
            if let Some(as_at) = children.iter().position(|&child| self.kind(child) == "as") {
                if let Some(&name) = children.get(as_at + 1) {
                    let line = self.line(name);
                    let name = self.text_string(name);
                    if !name.is_empty() {
                        self.facts.exports.push((name, line));
                    }
                }
            }
        }
        for (at, &child) in children.iter().enumerate() {
            match self.kind(child) {
                "export_clause" => {
                    // `export { a, b as c }` wraps each name in an
                    // `export_specifier`, so the clause's direct children are
                    // not the names themselves.
                    let mut walk = vec![child];
                    while let Some(node) = walk.pop() {
                        for inner in self.children(node) {
                            match self.kind(inner) {
                                "identifier" | "property_identifier" => {
                                    let line = self.line(inner);
                                    let name = self.text_string(inner);
                                    if !name.is_empty() {
                                        self.facts.exports.push((name, line));
                                    }
                                }
                                "export_specifier" | "module_export_name" => walk.push(inner),
                                _ => {}
                            }
                        }
                    }
                }
                "default" => {
                    if let Some(&value) = children[at + 1..].iter().find(|&&next| !self.is_layout(next)) {
                        let line = self.line(value);
                        self.record_export_object(value, line);
                        // A marker the resolver can see in the index: a default
                        // import names this file's default export, and a file
                        // without one must not fall back to another symbol.
                        if !self.facts.symbols.iter().any(|symbol| symbol.name == "default") {
                            self.add_symbol("default".to_string(), String::new(), KIND_FUNCTION, line, Vec::new());
                        }
                    }
                }
                _ => {}
            }
        }
    }

    /// The name a decorator/annotation/attribute node applies, without its
    /// arguments: `@app.route("/x")` is `app.route`.
    fn annotation_path(&self, id: u32) -> Option<String> {
        for child in self.children(id) {
            if self.is_layout(child) || self.kind(child) == "@" {
                continue;
            }
            let path = self.path_of(child);
            return (!path.is_empty()).then_some(path);
        }
        None
    }

    /// Annotations written on the declaration itself (Java/Kotlin modifiers,
    /// JS decorators, Swift attributes) plus the decorators pending from
    /// before it (Python writes those as siblings).
    fn take_annotations(&mut self, id: u32) -> Vec<String> {
        let mut out = std::mem::take(&mut self.pending_annotations);
        for child in self.children(id) {
            match self.kind(child) {
                "annotation" | "marker_annotation" | "annotation_item" | "decorator" | "attribute" => {
                    if let Some(path) = self.annotation_path(child) {
                        if !out.contains(&path) {
                            out.push(path);
                        }
                    }
                }
                "modifiers" | "modifier" | "declaration_modifiers" | "attribute_list" | "attributes"
                | "annotation_list" => {
                    for inner in self.children(child) {
                        if matches!(
                            self.kind(inner),
                            "annotation" | "marker_annotation" | "annotation_item" | "decorator" | "attribute"
                        ) {
                            if let Some(path) = self.annotation_path(inner) {
                                if !out.contains(&path) {
                                    out.push(path);
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        out
    }

    fn subtree_has_word(&self, id: u32, words: &[&str]) -> bool {
        let mut walk = vec![id];
        while let Some(node) = walk.pop() {
            if self.node(node).first_child == NONE {
                if words.contains(&self.text_string(node).as_str()) {
                    return true;
                }
            } else {
                walk.extend(self.children(node));
            }
        }
        false
    }

    pub(crate) fn bases(&self, id: u32) -> Vec<String> {
        let mut out = Vec::new();
        // Java writes the superclass and the interfaces in two clauses, so every
        // heritage child is read, not only the first.
        let heritage: Vec<u32> = self
            .children(id)
            .into_iter()
            .filter(|&child| {
                matches!(
                    self.kind(child),
                    "argument_list"
                        | "class_heritage"
                        | "extends_type_clause"
                        | "implements_clause"
                        | "superclass"
                        | "super_interfaces"
                        | "extends_interfaces"
                        // Swift and the languages that spell heritage as a colon
                        // clause: class C: Base, Proto / struct S: P.
                        | "inheritance_clause"
                        | "inheritance"
                        | "inheritance_specifier"
                        | "mixin_heritage"
                )
            })
            .collect();
        if heritage.is_empty() {
            return out;
        }
        // Source order: the stack pops the last pushed first.
        let mut walk: Vec<u32> = heritage.into_iter().rev().collect();
        while let Some(node) = walk.pop() {
            for child in self.children(node) {
                match self.kind(child) {
                    "identifier" | "type_identifier" => out.push(self.text_string(child)),
                    "attribute" | "member_expression" | "nested_type_identifier" => {
                        if let Some(last) = self.last_name(child) {
                            out.push(last);
                        }
                    }
                    "(" | ")" | "," | ":" | "extends" | "implements" | "with" | "argument_list" | "class_heritage"
                    | "implements_clause" | "type_arguments" => walk.push(child),
                    _ => walk.push(child),
                }
            }
        }
        out
    }

    /// The leftmost identifier under a node: for a generic type that is the
    /// constructor, which is the name the type goes by — `JsonString<LogEntry>`
    /// is `JsonString`, not the argument inside the angle brackets.
    pub(crate) fn first_name(&self, id: u32) -> Option<String> {
        let mut walk = vec![id];
        while let Some(node) = walk.pop() {
            let kind = self.kind(node);
            if matches!(kind, "identifier" | "property_identifier" | "type_identifier") {
                return Some(self.text_string(node));
            }
            let mut kids = Vec::new();
            let mut child = self.node(node).first_child;
            while child != NONE {
                kids.push(child);
                child = self.node(child).next_sibling;
            }
            for &child in kids.iter().rev() {
                walk.push(child);
            }
        }
        None
    }

    pub(crate) fn last_name(&self, id: u32) -> Option<String> {
        let mut last = None;
        let mut walk = vec![id];
        while let Some(node) = walk.pop() {
            let kind = self.kind(node);
            if matches!(kind, "identifier" | "property_identifier" | "type_identifier") {
                last = Some(self.text_string(node));
            }
            // Depth-first in source order, so the last name assigned is the
            // rightmost one: `func.placeholder` is `placeholder`. Pushing the
            // children left to right popped them right to left and left the
            // caller with `func`.
            let mut kids = Vec::new();
            let mut child = self.node(node).first_child;
            while child != NONE {
                kids.push(child);
                child = self.node(child).next_sibling;
            }
            for &child in kids.iter().rev() {
                walk.push(child);
            }
        }
        last
    }

    /// `def f(a, b=1, *c)`, `function f(a, {b}, ...c)`, `(a, b) => {}`,
    /// `func f(id int)`, `Item find(int id)`.
    pub(crate) fn params(&self, def: u32, list: u32) -> Vec<String> {
        let mut out = Vec::new();
        let list_kind = self.kind(list);
        // JS class heritage shares the slot but is not a parameter list.
        if list_kind == "class_heritage" {
            return out;
        }
        // Java and C-family declarations are `type name`, so the name is the
        // last identifier of the parameter, not the first (which is the type).
        let type_first = self.kinds.family == Family::Java;
        for child in self.children(list) {
            let kind = self.kind(child);
            match kind {
                "(" | ")" | "," | "[" | "]" | "{" | "}" | ":" => {}
                "parameter" | "identifier" | "required_parameter" | "optional_parameter" | "rest_parameter"
                | "typed_parameter" | "default_parameter" | "typed_default_parameter" | "list_splat_pattern"
                | "dictionary_splat_pattern" => {
                    if let Some(name) = self.parameter_name(child, type_first) {
                        out.push(name);
                    }
                }
                "object_pattern" | "array_pattern" => {
                    out.extend(self.pattern_names(child));
                }
                _ => {
                    if let Some(name) = self.parameter_name(child, type_first) {
                        out.push(name);
                    }
                }
            }
        }
        let _ = def;
        out
    }

    /// The `(name, type)` pairs a parameter list declares. The name is the one
    /// [`Self::params`] keeps; the type is the first other name leaf, which is
    /// the type in both spellings (`Place place`, `place: Place`) and the outer
    /// name of a generic (`List<Item>` is `List`). A receiver or `self` binds
    /// no variable here.
    pub(crate) fn param_types(&self, list: u32) -> Vec<(String, String)> {
        let mut out = Vec::new();
        let list_kind = self.kind(list);
        if list_kind == "class_heritage" {
            return out;
        }
        let type_first = self.kinds.family == Family::Java;
        for child in self.children(list) {
            let kind = self.kind(child);
            if matches!(kind, "(" | ")" | "," | "[" | "]" | "{" | "}" | ":" | ";" | "|" | "&") {
                continue;
            }
            let Some(name) = self.parameter_name(child, type_first) else { continue };
            if matches!(name.as_str(), "self" | "cls" | "this" | "_") {
                continue;
            }
            let mut leaves = Vec::new();
            self.collect_leaves(child, &mut leaves);
            let ty = leaves
                .into_iter()
                .filter(|&leaf| {
                    matches!(self.kind(leaf), "identifier" | "type_identifier" | "simple_identifier" | "name")
                })
                .map(|leaf| self.text_string(leaf))
                .find(|text| *text != name && !text.is_empty());
            // Only a type this file can name is a receiver: a class it
            // declares, or an imported one. `name string` and `ctx: Context`
            // (with no `Context` in the tree) bind no class, and keeping them
            // would only shadow a real variable.
            if let Some(ty) = ty.filter(|ty| self.type_is_known(ty)) {
                out.push((name, ty));
            }
        }
        out
    }

    /// Whether the file can name the type: it declares a class of that name
    /// or imports one under it.
    fn type_is_known(&self, ty: &str) -> bool {
        self.facts.symbols.iter().any(|symbol| symbol.kind == KIND_CLASS && symbol.name == ty)
            || self.facts.imports.iter().any(|import| import.name == ty || import.alias == ty)
    }

    /// The value of one enum member as a flow form: a literal is `0`, and a
    /// reference is its name - the same shapes the lexer writes.
    pub(crate) fn enum_member_value(&mut self, id: u32) -> String {
        if self.language.name == "csharp" {
            let children = self.children(id);
            if let Some(at) = children.iter().position(|&c| self.kind(c) == "=") {
                if let Some(&val) = children[at + 1..].iter().find(|&&c| !self.is_layout(c)) {
                    let f = self.form(val);
                    return if f.is_empty() { "0".to_string() } else { f };
                }
            }
            // Do not fall through to the member's own identifier when `=` has
            // a constant RHS (`Binary = 0x00`) or no `=` at all.
            return "0".to_string();
        }
        for child in self.children(id) {
            let kind = self.kind(child);
            if matches!(kind, "identifier") {
                let text = self.text_string(child);
                let mut form = String::from("[\"n\",");
                push_string(&mut form, &text);
                form.push(']');
                return form;
            }
            if kind.contains("literal") || kind == "number" || kind == "integer" {
                return "0".to_string();
            }
        }
        "0".to_string()
    }

    pub(crate) fn first_identifier(&self, id: u32) -> Option<String> {
        if matches!(self.kind(id), "identifier" | "property_identifier")
            || self.kinds.soft.contains(&self.kind(id))
        {
            return Some(self.text_string(id));
        }
        let mut child = self.node(id).first_child;
        while child != NONE {
            if let Some(name) = self.first_identifier(child) {
                return Some(name);
            }
            child = self.node(child).next_sibling;
        }
        None
    }

    /// The parameter's own name: the first identifier of a `name type` list
    /// (Go) and the last of a `type name` one (Java, `List<Item> items`).
    pub(crate) fn parameter_name(&self, id: u32, type_first: bool) -> Option<String> {
        if !type_first {
            return self.first_identifier(id);
        }
        let mut leaves = Vec::new();
        self.collect_leaves(id, &mut leaves);
        leaves
            .into_iter()
            .filter(|&leaf| matches!(self.kind(leaf), "identifier"))
            .next_back()
            .map(|leaf| self.text_string(leaf))
    }

}

/// Append the items of a value to `out`, flattening nested merges: the
/// one-pass lexer writes `i < n && j` as one flat merge, the tree nests one
/// per operator.
fn flat_merge(form: &str, out: &mut Vec<String>) {
    let Some(inner) = form.strip_prefix("[\"m\",[").and_then(|s| s.strip_suffix("]]")) else {
        out.push(form.to_string());
        return;
    };
    let bytes = inner.as_bytes();
    let (mut depth, mut start, mut quoted, mut escaped) = (0usize, 0usize, false, false);
    for (at, &b) in bytes.iter().enumerate() {
        if quoted {
            match b {
                _ if escaped => escaped = false,
                b'\\' => escaped = true,
                b'"' => quoted = false,
                _ => {}
            }
            continue;
        }
        match b {
            b'"' => quoted = true,
            b'[' => depth += 1,
            b']' => depth = depth.saturating_sub(1),
            b',' if depth == 0 => {
                flat_merge(&inner[start..at], out);
                start = at + 1;
            }
            _ => {}
        }
    }
    if start < inner.len() {
        flat_merge(&inner[start..], out);
    }
}

/// Byte offset of the start of each line, so a node's line is a binary search.
fn line_starts(src: &[u8]) -> Vec<u32> {
    let mut out = vec![0u32];
    for (index, byte) in src.iter().enumerate() {
        if *byte == b'\n' {
            out.push(index as u32 + 1);
        }
    }
    out
}

impl<'a> Walker<'a> {
}

impl<'a> Walker<'a> {



}

impl<'a> Walker<'a> {
}

impl<'a> Walker<'a> {
}

impl<'a> Walker<'a> {
}


impl<'a> Walker<'a> {
}


impl<'a> Walker<'a> {
}


impl<'a> Walker<'a> {
}


impl<'a> Walker<'a> {
}


impl<'a> Walker<'a> {
}


impl<'a> Walker<'a> {
}


impl<'a> Walker<'a> {
}

impl<'a> Walker<'a> {
}

#[cfg(test)]
mod accessor_name_tests {
    use super::*;
    use crate::deep_integration::{self, Lang};

    /// `get` and `set` are the words a grammar uses for accessors, so a
    /// function that carries one as its own name arrives with that anonymous
    /// token instead of an `identifier`, and the walk named nothing: the lexer
    /// had `set` and the CST had `<anonymous>`, which is a fallback on every
    /// `module.exports` helper called `set` in the wild.
    #[test]
    fn a_function_named_set_or_get_still_has_a_name() {
        for (source, expected) in [
            ("function set(a, b) { return a; }", "set"),
            ("function get(a) { return a; }", "get"),
            ("function setter(a) { return a; }", "setter"),
            ("return function async(_x) {};", "async"),
        ] {
            let tree = deep_integration::parse_file(source.as_bytes(), Lang::JavaScript).expect("a tree");
            let facts = extract(source.as_bytes(), &tree, Lang::JavaScript);
            let names: Vec<&str> = facts.symbols.iter().map(|symbol| symbol.name.as_str()).collect();
            assert!(names.contains(&expected), "{source} named {names:?}");
        }
    }

    #[test]
    fn a_bound_function_expression_takes_the_declarator_name() {
        let source = "const noopfn = function() {\n    ;\n}.bind();\n";
        let tree = deep_integration::parse_file(source.as_bytes(), Lang::JavaScript).expect("a tree");
        let facts = extract(source.as_bytes(), &tree, Lang::JavaScript);
        let names: Vec<&str> = facts.symbols.iter().map(|symbol| symbol.name.as_str()).collect();
        assert!(names.contains(&"noopfn"), "{source} named {names:?}");
        assert!(!names.iter().any(|name| name.starts_with("<anonymous>")), "{source} named {names:?}");
    }
}

impl<'a> Walker<'a> {


}

impl<'a> Walker<'a> {
}

impl<'a> Walker<'a> {
}

impl<'a> Walker<'a> {
}

impl<'a> Walker<'a> {

}

impl<'a> Walker<'a> {

}

impl<'a> Walker<'a> {

}
impl<'a> Walker<'a> {
}

impl<'a> Walker<'a> {
}

impl<'a> Walker<'a> {

}

impl<'a> Walker<'a> {

}

impl<'a> Walker<'a> {
}

/// For each line `1..=n_lines` of a file, over `spans` = (start, end, symbol)
/// sorted by start: the last span in that order that opened at or before the
/// line and has not ended (0 when none), the same among symbols below
/// `orig_n_syms`, and the last span that opened at or before the line. What a
/// per-line scan of every opened span answers, in one pass: lines only grow,
/// so a span that has ended is ended for every later line, and the last open
/// span is the top of a stack once the ended ones above it are popped.
fn span_owners(spans: &[(u32, u32, usize)], n_lines: usize, orig_n_syms: usize) -> Vec<(usize, usize, Option<usize>)> {
    let mut out = vec![(0usize, 0usize, None); n_lines + 1];
    let mut next = 0usize;
    let mut open: Vec<usize> = Vec::new();
    let mut open_orig: Vec<usize> = Vec::new();
    for (ln, slot) in out.iter_mut().enumerate().skip(1) {
        let line = ln as u32;
        while next < spans.len() && spans[next].0 <= line {
            open.push(next);
            if spans[next].2 < orig_n_syms {
                open_orig.push(next);
            }
            next += 1;
        }
        for stack in [&mut open, &mut open_orig] {
            while stack.last().is_some_and(|&at| spans[at].1 < line) {
                stack.pop();
            }
        }
        let inner = open.last().map_or(0, |&at| spans[at].2);
        let inner_orig = open_orig.last().map_or(0, |&at| spans[at].2);
        let last = next.checked_sub(1).map(|at| spans[at].2);
        *slot = (inner, inner_orig, last);
    }
    out
}

impl<'a> Walker<'a> {

}

impl<'a> Walker<'a> {

}

impl<'a> Walker<'a> {

}

impl<'a> Walker<'a> {



}

impl<'a> Walker<'a> {


}

impl<'a> Walker<'a> {
}

impl<'a> Walker<'a> {
}

impl<'a> Walker<'a> {
}

impl<'a> Walker<'a> {
}

impl<'a> Walker<'a> {
}

impl<'a> Walker<'a> {
}

impl<'a> Walker<'a> {
}

impl<'a> Walker<'a> {
}

impl<'a> Walker<'a> {
}

impl<'a> Walker<'a> {











}

impl<'a> Walker<'a> {
}

impl<'a> Walker<'a> {
}

impl<'a> Walker<'a> {
}

impl<'a> Walker<'a> {
}

impl<'a> Walker<'a> {


}

impl<'a> Walker<'a> {

}

impl<'a> Walker<'a> {
}
