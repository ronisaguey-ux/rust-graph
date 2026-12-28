//! Java and C#: generics, annotations and attributes are layout, not symbols.
//!
//! The construct that breaks a naive reader is never the class: it is the
//! `@Bean("x")` in front of it, the `<T extends Comparable<T>>` in its header
//! and the `[JsonPropertyName("id")]` above a field. Each of those carries a
//! name that a scanner can mistake for a declaration, and the phase's claim is
//! that the CST record invents none of them and drops none the lexer reads.
//!
//! The fixture rows below are one construct each; the ignored test at the
//! bottom is the corpus measurement (`CORPUS45=... cargo test --test
//! facts_java_csharp -- --ignored`).
#![cfg(all(feature = "deep", feature = "parser"))]

#[path = "../src/facts.rs"]
mod facts;
#[path = "../src/json.rs"]
mod json;
#[path = "../src/langs.rs"]
mod langs;
#[path = "../src/lexer.rs"]
mod lexer;
#[path = "../src/expr.rs"]
mod expr;
#[path = "../src/parser.rs"]
mod parser;
#[path = "../src/index.rs"]
mod index;
#[path = "../src/resolve.rs"]
mod resolve;
#[path = "../src/sha256.rs"]
mod sha256;
#[path = "../src/deep/mod.rs"]
mod deep;
#[path = "../src/deep_facts/mod.rs"]
mod deep_facts;
#[path = "../src/pipeline.rs"]
mod pipeline;

use pipeline::gate::*;

use deep_integration::Lang;
use facts::Facts;

fn lexer_facts(extension: &str, source: &str) -> Facts {
    let language = langs::by_content(extension, source.as_bytes()).expect("a Java or C# row");
    parser::parse(source.as_bytes(), language)
}

fn deep_facts(lang: Lang, source: &str) -> Facts {
    let cst = deep_integration::parse_file(source.as_bytes(), lang).expect("a deep parse");
    deep_facts::extract(source.as_bytes(), &cst, lang)
}

/// Symbol keys, which is what the guard pairs on.
fn keys(facts: &Facts) -> Vec<String> {
    facts.symbols.iter().map(|symbol| symbol.key.clone()).collect()
}

/// One row per construct the phase names. Both readers must agree on the symbol
/// table, so an annotation or a type parameter that becomes a symbol fails.
const COVERAGE: &[(&str, &str, Lang, &str)] = &[
    (
        "Java: a generic class and a bounded type parameter",
        "java",
        Lang::Java,
        "public class Box<T extends Comparable<T>> {\n    private final T value;\n\n    public Box(T value) {\n        this.value = value;\n    }\n\n    public T get() {\n        return value;\n    }\n}\n",
    ),
    (
        "Java: a generic method with its own type parameter",
        "java",
        Lang::Java,
        "public class Lists {\n    public static <E> List<E> of(E one) {\n        return List.of(one);\n    }\n}\n",
    ),
    (
        "Java: annotations with element values on a class and a method",
        "java",
        Lang::Java,
        "@RestController\n@RequestMapping(path = \"/users\", produces = \"application/json\")\npublic class UserController {\n    @GetMapping(\"/{id}\")\n    @ResponseBody\n    public User find(@PathVariable(\"id\") long id) {\n        return service.find(id);\n    }\n}\n",
    ),
    (
        "Java: an annotation type and a type-use annotation",
        "java",
        Lang::Java,
        "@Retention(RetentionPolicy.RUNTIME)\npublic @interface Marker {\n    String value() default \"\";\n}\n\nclass Uses {\n    void f(@Nullable String name) {\n        render(name);\n    }\n}\n",
    ),
    (
        "C#: a generic class and a generic method with constraints",
        "cs",
        Lang::CSharp,
        "public class Cache<TKey, TValue> where TKey : notnull {\n    private readonly Dictionary<TKey, TValue> _items = new();\n\n    public TValue Get(TKey key) {\n        return _items[key];\n    }\n}\n",
    ),
    (
        "C#: attributes with arguments on a class, a method and a parameter",
        "cs",
        Lang::CSharp,
        "[ApiController]\n[Route(\"api/[controller]\")]\npublic class ItemsController : ControllerBase\n{\n    [HttpGet(\"{id}\")]\n    public ActionResult<Item> Get([FromRoute] int id)\n    {\n        return Find(id);\n    }\n}\n",
    ),
    (
        "Java: a type-parameter annotation and nested generic bounds",
        "java",
        Lang::Java,
        "public class Registry<@NonNull K, V extends List<? extends Number>> {\n    private final Map<K, List<V>> rows = new HashMap<>();\n\n    public <R extends Comparable<R>> R pick(Comparator<R> order) {\n        return order.first();\n    }\n}\n",
    ),
    (
        "C#: a return-value attribute and generic constraints with an interface",
        "cs",
        Lang::CSharp,
        "public class Repo<T> where T : class, IEntity<T>, new()\n{\n    [return: NotNull]\n    public T Load<TKey>(TKey key) where TKey : struct\n    {\n        return Find<T>(key);\n    }\n}\n",
    ),
    (
        "C#: attributes on an auto-property",
        "cs",
        Lang::CSharp,
        "public class Item\n{\n    [JsonPropertyName(\"id\")]\n    [Required]\n    public int Id { get; init; }\n\n    [JsonIgnore]\n    public string? Note { get; set; }\n}\n",
    ),
    (
        "C#: an attribute type and an assembly-level attribute",
        "cs",
        Lang::CSharp,
        "[assembly: AssemblyVersion(\"1.0.0.0\")]\n\n[AttributeUsage(AttributeTargets.Class)]\npublic sealed class MarkerAttribute : Attribute\n{\n}\n",
    ),
];

/// Shapes that still disagree, with the exact disagreement.
const KNOWN_GAPS: &[(&str, &str, Lang, &str, &str)] = &[];

/// An assignment in an argument list is the one-pass reader's keyword form
/// only when it is a plain `name = value`: `f(index = mid)` is
/// `k(index):n:mid` on both sides, while an augmented `f(est >>>= 1)` and a
/// field target `f(holder.priority = p)` are merges of names, and the keyed
/// form `k(est):0` / `k():n:p` was a value the lexer never writes.
#[test]
fn a_java_argument_assignment_is_keyed_only_when_it_is_a_plain_name() {
    let cases = [
        ("a plain name assignment", "class Combo {\n    int index;\n    void f(int mid) {\n        g(index = mid);\n    }\n}\n"),
        (
            "an augmented assignment after a keyed one",
            "class Combo {\n    int index, est;\n    void f(int mid) {\n        g(index = mid, est >>>= 1);\n    }\n}\n",
        ),
        (
            "a field target",
            "class Threads {\n    void setPriority0(int p) {}\n    void f(Holder holder, int newPriority) {\n        setPriority0(holder.priority = newPriority);\n    }\n}\n",
        ),
    ];
    let mut failed: Vec<String> = Vec::new();
    for (name, source) in cases {
        let lexer = lexer_facts("java", source);
        let deep = deep_facts(Lang::Java, source);
        let verdict = pipeline::loses(&lexer, &deep);
        if verdict.lost() {
            failed.push(format!("{name}: {verdict:?}"));
        }
    }
    assert!(failed.is_empty(), "a Java argument assignment disagrees with the lexer:\n{}", failed.join("\n"));
}

/// `((Outer.Impl) ret).sym = v`: a cast's type is a path, and the target
/// list named only its last segment (`Implret.sym` for `Outer.Implret.sym`).
#[test]
fn a_java_cast_target_keeps_its_qualified_type() {
    let source = "class A {\n    static class Outer { static class Impl { int sym; } }\n    void f(Object ret) {\n        ((Outer.Impl) ret).sym = 1;\n    }\n}\n";
    let lexer = lexer_facts("java", source);
    let deep = deep_facts(Lang::Java, source);
    let verdict = pipeline::loses(&lexer, &deep);
    assert!(!verdict.lost(), "{verdict:?}");
}

/// `for (Object u; (u = next()) != null;)`: the condition's assignment is an
/// assignment event of its own to the one-pass reader, and a condition read
/// only as a value left it out of the record.
#[test]
fn a_java_for_condition_assignment_writes_its_event() {
    let source = "class A {\n    Object next() { return null; }\n    void f() {\n        for (Object u; (u = next()) != null;)\n            u.hashCode();\n    }\n}\n";
    let lexer = lexer_facts("java", source);
    let deep = deep_facts(Lang::Java, source);
    let verdict = pipeline::loses(&lexer, &deep);
    assert!(!verdict.lost(), "{verdict:?}");
}

/// The symbol table each row must produce. Generics, annotations and
/// attributes contribute no names of their own: `Box<T extends Comparable<T>>`
/// declares `Box`, its constructor and its getter, and nothing else.
///
/// A field is a member of its type (1784a588, 18b87c53), so `Box.value`,
/// `Cache._items` and `Registry.rows` are declared rows like a method is;
/// annotations, attributes and type parameters still contribute none.
const EXPECTED: &[&[&str]] = &[
    &["<module>", "Box", "Box.value", "Box.Box", "Box.get"],
    &["<module>", "Lists", "Lists.of"],
    &["<module>", "UserController", "UserController.find"],
    &["<module>", "Marker", "Marker.value", "Uses", "Uses.f"],
    &["<module>", "Cache", "Cache._items", "Cache.Get"],
    &["<module>", "ItemsController", "ItemsController.Get"],
    &["<module>", "Registry", "Registry.rows", "Registry.pick"],
    &["<module>", "Repo", "Repo.Load"],
    &["<module>", "Item"],
    &["<module>", "MarkerAttribute"],
];

#[test]
fn every_generic_and_annotation_construct_declares_exactly_its_own_names() {
    let mut failed: Vec<String> = Vec::new();
    for (index, (name, _, lang, source)) in COVERAGE.iter().enumerate() {
        let deep = deep_facts(*lang, source);
        let got = keys(&deep);
        let want: Vec<String> = EXPECTED[index].iter().map(|key| (*key).to_string()).collect();
        if got != want {
            failed.push(format!("{name}: got {got:?}, want {want:?}"));
        }
    }
    assert!(failed.is_empty(), "a generic, an annotation or an attribute moved the symbols:\n{}", failed.join("\n"));
}

#[test]
fn the_known_generic_gaps_are_still_gaps() {
    for (name, extension, lang, source, disagreement) in KNOWN_GAPS {
        let lexer = lexer_facts(extension, source);
        let deep = deep_facts(*lang, source);
        assert!(
            pipeline::loses(&lexer, &deep).lost(),
            "{name} now reads cleanly — move it into COVERAGE: {disagreement}"
        );
    }
}

/// The corpus measurement: both corpora, a deterministic sample, and the one
/// thing this phase claims — an annotation or an attribute never becomes a
/// symbol. A symbol counts as invented when its short name is the name of a
/// decorator in the same file and the file never declares a type of that name
/// (`@interface Marker` declares `Marker`; `@Override` declares nothing).
///
/// ```text
/// CORPUS45=/home/roni/Roni_workspace/corpus45 SAMPLE=300 \
///   cargo test --features "deep parser" --test facts_java_csharp -- --ignored --nocapture
/// ```
#[test]
#[ignore = "reads the corpus at $CORPUS45"]
fn the_java_and_csharp_corpora_invent_no_symbols() {
    use std::path::Path;
    let root = std::env::var("CORPUS45").unwrap_or_else(|_| "/home/roni/Roni_workspace/corpus45".to_string());
    let sample: usize = std::env::var("SAMPLE").ok().and_then(|value| value.parse().ok()).unwrap_or(300);
    let mut checked = 0usize;
    let mut symbols = 0usize;
    let mut invented_files = 0usize;
    let mut invented_examples: Vec<String> = Vec::new();
    for (folder, extension, lang) in [("java", "java", Lang::Java), ("csharp", "cs", Lang::CSharp)] {
        let mut paths: Vec<std::path::PathBuf> = Vec::new();
        let mut walk = vec![Path::new(&root).join(folder)];
        while let Some(dir) = walk.pop() {
            let Ok(entries) = std::fs::read_dir(&dir) else { continue };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    walk.push(path);
                } else if path.extension().and_then(|it| it.to_str()).is_some_and(|it| it == extension) {
                    paths.push(path);
                }
            }
        }
        paths.sort();
        if paths.len() > sample {
            let stride = paths.len() / sample;
            paths = paths.into_iter().step_by(stride.max(1)).take(sample).collect();
        }
        let _ = extension;
        for path in paths {
            let Ok(bytes) = std::fs::read(&path) else { continue };
            let Ok(text) = std::str::from_utf8(&bytes) else { continue };
            let Some(cst) = deep_integration::parse_file(&bytes, lang) else { continue };
            if cst.degraded() {
                continue;
            }
            checked += 1;
            let deep = deep_facts::extract(&bytes, &cst, lang);
            symbols += deep.symbols.len();
            let decorators = decorator_names(text, lang);
            let invented: Vec<&String> = deep
                .symbols
                .iter()
                .filter(|symbol| symbol.key != "<module>")
                .filter(|symbol| {
                    let short = symbol.key.rsplit('.').next().unwrap_or(&symbol.key);
                    decorators.contains(short) && !declares_type(text, short) && !declares_member(text, short)
                })
                .map(|symbol| &symbol.key)
                .collect();
            if !invented.is_empty() {
                invented_files += 1;
                if invented_examples.len() < 20 {
                    invented_examples.push(format!("{path:?}: {invented:?}"));
                }
            }
        }
    }
    println!(
        "CORPUS {checked} files, {symbols} symbols: {invented_files} files invent a symbol from an annotation or attribute\n  {}",
        invented_examples.join("\n  ")
    );
    assert_eq!(invented_files, 0, "{invented_files} of {checked} files invent a symbol from layout");
}

/// The names that decorate rather than declare, per language. Comments are
/// stripped first: a `{@code X}` javadoc tag is not an annotation and a `[0]`
/// in a comment is not an attribute.
fn decorator_names(source: &str, lang: Lang) -> std::collections::HashSet<String> {
    let mut out = std::collections::HashSet::new();
    let mut in_block = false;
    for line in source.lines() {
        let mut text = line;
        if in_block {
            match text.find("*/") {
                Some(end) => {
                    text = &text[end + 2..];
                    in_block = false;
                }
                None => continue,
            }
        }
        if let Some(start) = text.find("/*") {
            if text[start + 2..].find("*/").is_none() {
                in_block = true;
            }
            text = &text[..start];
        }
        if let Some(at) = text.find("//") {
            text = &text[..at];
        }
        let trimmed = text.trim_start();
        let mut word = |after: &str| {
            let mut chars = after.chars();
            let first = chars.next()?;
            if !(first.is_alphabetic() || first == '_') {
                return None;
            }
            let mut name = String::from(first);
            for ch in chars {
                if ch.is_alphanumeric() || ch == '_' || ch == '.' {
                    name.push(ch);
                } else {
                    break;
                }
            }
            Some(name.rsplit('.').next().unwrap_or(&name).to_string())
        };
        match lang {
            Lang::Java => {
                if let Some(at) = trimmed.find('@') {
                    let after = &trimmed[at + 1..];
                    if !after.starts_with("interface") {
                        if let Some(name) = word(after) {
                            out.insert(name);
                        }
                    }
                }
            }
            _ => {
                // An attribute section is line-initial: `[Route("x")]`.
                if let Some(after) = trimmed.strip_prefix('[') {
                    if let Some(name) = word(after) {
                        out.insert(name);
                    }
                }
            }
        }
    }
    out
}

/// Whether the file declares a member of this name: `public Task Test()` is a
/// method even when `[Test]` above it is an attribute, and the attribute line
/// itself does not count as the declaration.
fn declares_member(source: &str, name: &str) -> bool {
    let needle = format!("{name}(");
    source.lines().any(|line| {
        let stripped = line.trim_start();
        !stripped.starts_with('[') && !stripped.starts_with('@') && line.contains(&needle)
    })
}

/// Whether the file declares a type of this name, which is what makes
/// `@interface Marker` or `class MarkerAttribute` a declaration and not layout.
fn declares_type(source: &str, name: &str) -> bool {
    ["class", "interface", "enum", "record", "struct", "delegate", "protocol", "@interface"]
        .iter()
        .any(|keyword| source.contains(&format!("{keyword} {name}")) || source.contains(&format!("{keyword} {name}<")))
}

/// An annotation is layout: it never becomes an event.
///
/// The claim this test pins is narrower than the symbol table above. A scanner
/// that turns `@Override` into a call still declares the right symbols — the
/// damage shows up in the flows, where an annotation appears as a call the
/// source never made. So each row parses a function twice, once with three
/// annotations and once without, and the events of the function must agree in
/// both count and text. Kotlin is not a row yet: its lexer states an event for
/// a bare annotation and nothing for one with arguments, so the parity there is
/// a reader problem for the Kotlin lanes, recorded in the queue.
/// The plain twin keeps the same line count — three blank
/// lines where the annotations sit — because the events carry line numbers and
/// a shifted body is not a disagreement.
#[test]
fn an_annotation_never_becomes_an_event() {
    const ROWS: [(&str, Lang, &str, &str, &str); 2] = [
        (
            "Java",
            Lang::Java,
            "class C {\n    @Override\n    @Deprecated\n    @SuppressWarnings(\"unchecked\")\n    int f(int x) {\n        return g(x) + 1;\n    }\n}\n",
            "class C {\n\n\n\n    int f(int x) {\n        return g(x) + 1;\n    }\n}\n",
            "C.f",
        ),
        (
            "C#",
            Lang::CSharp,
            "class C {\n    [Obsolete]\n    [UsedImplicitly]\n    [SuppressMessage(\"A\", \"B\")]\n    int F(int x) {\n        return G(x) + 1;\n    }\n}\n",
            "class C {\n\n\n\n    int F(int x) {\n        return G(x) + 1;\n    }\n}\n",
            "C.F",
        ),
    ];
    let mut failed: Vec<String> = Vec::new();
    for (name, lang, decorated, plain, key) in ROWS {
        let with = deep_facts(lang, decorated);
        let without = deep_facts(lang, plain);
        let pick = |facts: &Facts| -> Option<String> {
            facts.symbols.iter().find(|symbol| symbol.key == key).map(|symbol| symbol.events.clone())
        };
        let (Some(with_events), Some(without_events)) = (pick(&with), pick(&without)) else {
            failed.push(format!("{name}: {key} is missing from one of the two parses"));
            continue;
        };
        if with_events != without_events {
            failed.push(format!(
                "{name}: three annotations changed the events of {key}\n  with: {with_events}\n  without: {without_events}"
            ));
        }
    }
    assert!(failed.is_empty(), "an annotation became an event:\n{}", failed.join("\n"));
}

/// `(T)(object)v` and `(Mode)(_mode & Mask)`: a parenthesised type followed by
/// a parenthesised operand is a cast. Before, the first was an error node (the
/// file fell back) and the second an invocation of a parenthesised name.
#[test]
fn a_csharp_cast_of_a_parenthesised_operand_parses() {
    let source = "class C {\n    object F(object v, int m) {\n        var s = (string)(object)v;\n        var o = (Mode)(m & 3);\n        return (ulong)(long)(object)v;\n    }\n}\n";
    let cst = deep_integration::parse_file(source.as_bytes(), Lang::CSharp).expect("a deep parse");
    assert_eq!(cst.errors, 0);
}

/// `_items = [];` and `return [1, ..rest];`: C# 12's collection expression.
/// It was an error node, and the recovery after it filed the next
/// `_items[index] = value` under the target `index`.
#[test]
fn a_csharp_collection_expression_parses() {
    let source = "class L {\n    int[] _items;\n    void Reset(int index, int value) {\n        _items = [];\n        _items[index] = value;\n    }\n    int[] Join(int[] rest) {\n        return [1, ..rest];\n    }\n}\n";
    let cst = deep_integration::parse_file(source.as_bytes(), Lang::CSharp).expect("a deep parse");
    assert_eq!(cst.errors, 0);
    let facts = deep_facts::extract(source.as_bytes(), &cst, Lang::CSharp);
    let reset = facts.symbols.iter().find(|symbol| symbol.key == "L.Reset").expect("L.Reset");
    assert!(reset.events.contains("[\"a\",5,[\"_items\"],[\"n\",\"value\"]"), "{}", reset.events);
    // The value is a list of its elements, as the lexer writes `[...]`.
    let join = facts.symbols.iter().find(|symbol| symbol.key == "L.Join").expect("L.Join");
    assert!(join.events.contains("[\"r\",8,[\"t\",[0,[\"n\",\"rest\"]]]]"), "{}", join.events);
}

/// `[global::System.Serializable()]`: a generated DataSet writes every
/// attribute with an alias-qualified name, and the attribute name rule only
/// knew `.` between segments, so each one was an ERROR node that recovery
/// spread over the class header below it.
#[test]
fn a_csharp_attribute_with_an_alias_qualified_name_parses() {
    let source = "namespace N {\n    [global::System.Serializable()]\n    [global::System.ComponentModel.DesignerCategoryAttribute(\"code\")]\n    public partial class C : global::System.Data.DataSet {\n    }\n}\n";
    let cst = deep_integration::parse_file(source.as_bytes(), Lang::CSharp).expect("a deep parse");
    assert_eq!(cst.errors, 0);
}

/// `[Obsolete] int P { get; set; }`, `[Fact] void Test() { }`, `[Inject]
/// IFoo _foo;`: an attribute decorates a member and never becomes its name.
/// The one-pass reader consumes a method's attributes with its head and files
/// a property's or a field's on the enclosing statement, so the CST must agree
/// on both the name and the scope - and a bare attribute is a name, never a
/// call.
#[test]
fn a_csharp_member_attribute_keeps_the_member_its_name() {
    const CASES: &[(&str, &str, Option<&str>, &str)] = &[
        ("a bare property attribute", "[Obsolete]\npublic int P { get; set; }", None, "Obsolete"),
        ("a called property attribute", "[Obsolete(\"x\")]\npublic int P { get; set; }", None, "Obsolete"),
        ("a bare method attribute", "[Fact]\npublic void Test() { }", Some("C.Test"), "Fact"),
        ("a called method attribute", "[Fact(\"x\")]\npublic void Test() { }", Some("C.Test"), "Fact"),
        ("a bare field attribute", "[Inject]\nprivate IFoo _foo;", None, "Inject"),
        ("a called field attribute", "[Inject(typeof(X))]\nprivate IFoo _foo;", None, "Inject"),
    ];
    let calls = |facts: &Facts, attribute: &str| -> Vec<(String, u32)> {
        let mut out: Vec<(String, u32)> = facts
            .symbols
            .iter()
            .flat_map(|symbol| {
                symbol.calls.iter().filter_map(|call| {
                    let leaf = call.path.rsplit('.').next().unwrap_or(&call.path);
                    (leaf == attribute).then(|| (symbol.key.clone(), call.line))
                })
            })
            .collect();
        out.sort();
        out
    };
    let mut problems: Vec<String> = Vec::new();
    for (what, member, symbol, attribute) in CASES {
        let source = format!("class C {{\n    {member}\n}}\n");
        let lexer = lexer_facts("cs", &source);
        let cst = deep_facts(Lang::CSharp, &source);
        for (reader, facts) in [("lexer", &lexer), ("cst", &cst)] {
            if let Some(named) = facts.symbols.iter().find(|symbol| symbol.name == *attribute) {
                problems.push(format!("{what} [{reader}]: `{attribute}` became a symbol `{}`", named.key));
            }
            if let Some(symbol) = symbol {
                if !facts.symbols.iter().any(|found| found.key == *symbol) {
                    problems.push(format!("{what} [{reader}]: no symbol `{symbol}`"));
                }
            }
        }
        let (lexer_calls, cst_calls) = (calls(&lexer, attribute), calls(&cst, attribute));
        if lexer_calls != cst_calls {
            problems.push(format!(
                "{what}: the attribute's calls {cst_calls:?} (cst) != {lexer_calls:?} (lexer)"
            ));
        }
    }
    assert!(problems.is_empty(), "a C# member attribute moved a name or a scope:\n{}", problems.join("\n"));
}

/// `{ "*" }` is a list, also of one value, and the `u8` of a raw string is no name.
#[test]
fn a_csharp_list_and_a_utf8_text_are_read_alike() {
    let source = "class C {\n    string[] A = { \"*\" };\n    string[] B { get; set; } = { \"*\" };\n    byte[] D = \"\"\"\n        {}\n        \"\"\"u8.ToArray();\n}\n";
    for (reader, facts) in [("lexer", lexer_facts("cs", source)), ("cst", deep_facts(Lang::CSharp, source))] {
        let events: String = facts.symbols.iter().map(|symbol| symbol.events.to_string()).collect();
        assert!(events.contains(r#"["a",2,["A"],["m",[0]],0]"#), "{reader}: {events}");
        assert!(events.contains(r#"["x",3,["m",[0]]]"#), "{reader}: {events}");
        assert!(facts.symbols.iter().flat_map(|symbol| &symbol.calls).all(|call| call.path == ".ToArray"), "{reader}: {events}");
    }
}
