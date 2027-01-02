//! PHP values that both readers once took for something else.
//!
//! - `array('k' => $v)` is a list of its values, as `['k' => $v]` is
//!   (php-src zip/examples/addglob.php:7, `$options = array(...)`).
//! - `(int) ($argv[1] ?? 2048)` is its operand (php-src hash/bench.php:6).
//! - `"zip://$name#$file"` is the merge of the paths written in it
//!   (php-src zip/examples/encryption.php:47).
//! - `isset`, `empty` and `unset` are calls named after the keyword
//!   (php-src mbstring/ucgendat/ucgendat.php:517).
//! - `\lzf_compress(...)` calls the whole name without its first `\`
//!   (laravel Redis/Connections/PacksPhpRedisValues.php:55).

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

#[allow(unused_imports)]
use pipeline::gate::*;

use deep_integration::Lang;

fn records(source: &str) -> (facts::Facts, facts::Facts) {
    let language = langs::by_content("php", source.as_bytes()).expect("a PHP row");
    let lexer = parser::parse(source.as_bytes(), language);
    let cst = deep_integration::parse_file(source.as_bytes(), Lang::Php).expect("a PHP tree");
    let deep = deep_facts::extract(source.as_bytes(), &cst, Lang::Php);
    (lexer, deep)
}

/// The events of `f` with each call's place in the call table replaced by the
/// name at that place: references share the table, so the place moves when a
/// name is read on an earlier line, and the name is what the event means.
fn named(f: &facts::Symbol) -> String {
    let mut out = String::new();
    let mut rest = f.events.as_str();
    while let Some(at) = rest.find("[\"c\",") {
        let (head, tail) = rest.split_at(at + 5);
        out.push_str(head);
        let end = tail.find(',').expect("a call has a receiver");
        let call = tail[..end].parse::<usize>().ok().and_then(|index| f.calls.get(index)).expect("the call is in the table");
        out.push_str(&format!("\"{}\"", call.path));
        rest = &tail[end..];
    }
    out + rest
}

/// `body` wrapped in `function f() { ... }`, starting on line 3: the verdict
/// must hold and every `event` must be among the CST's events for `f`.
fn agrees(body: &str, events: &[&str]) {
    let source = format!("<?php\nfunction f()\n{{\n{body}}}\n");
    let (lexer, deep) = records(&source);
    let verdict = pipeline::loses_in(&lexer, &deep, &source);
    assert!(!verdict.lost(), "{source}: {}", verdict.detail());
    let f = deep.symbols.iter().find(|row| row.name == "f").expect("the function");
    let have = named(f);
    for event in events {
        assert!(have.contains(event), "{event} not in {have}");
    }
}

#[test]
fn an_array_expression_is_its_values() {
    agrees(
        "    $a = array('remove_path' => '/home', 'add_path' => 'images/');\n    $b = array('k' => $x, 'j' => g($y));\n    $c = array($x => $y);\n    $d = array();\n",
        &[
            "[\"a\",4,[\"a\"],0,0]",
            "[\"a\",5,[\"b\"],[\"m\",[[\"n\",\"x\"],[\"c\",\"g\",0,[[\"n\",\"y\"]]]]],0]",
            "[\"a\",6,[\"c\"],[\"n\",\"y\"],0]",
            "[\"a\",7,[\"d\"],0,0]",
        ],
    );
}

#[test]
fn a_cast_is_its_operand() {
    agrees(
        "    $data = str_repeat(\"\\x00\", (int) ($argv[1] ?? 2048));\n    $s = (string) ($y);\n    $d = (int) $x;\n",
        &[
            "[\"a\",4,[\"data\"],[\"c\",\"str_repeat\",0,[0,[\"n\",\"argv\"]]],0]",
            "[\"a\",5,[\"s\"],[\"n\",\"y\"],0]",
            "[\"a\",6,[\"d\"],[\"n\",\"x\"],0]",
        ],
    );
}

#[test]
fn a_double_quoted_string_is_the_paths_written_in_it() {
    agrees(
        "    $text = file_get_contents(\"zip://$name#$file\", false, $ctx);\n    $a = \"x {$o->p} $this->q\";\n    $b = \"x ${v} \\$no $1\";\n    $c = 'single $x';\n",
        &[
            "[\"m\",[[\"n\",\"name\"],[\"n\",\"file\"]]]",
            "[\"a\",5,[\"a\"],[\"m\",[[\"n\",\"o.p\"],[\"n\",\"self.q\"]]],0]",
            "[\"a\",6,[\"b\"],[\"n\",\"v\"],0]",
            "[\"a\",7,[\"c\"],0,0]",
        ],
    );
}

#[test]
fn isset_empty_and_unset_are_calls() {
    agrees(
        "    unset($data->caseMaps['title'][$code]);\n    $r = isset($x['k']) && empty($y);\n",
        &[
            "[\"x\",4,[\"c\",\"unset\",0,[[\"n\",\"data.caseMaps\"]]]]",
            "[\"a\",5,[\"r\"],[\"m\",[[\"c\",\"isset\",0,[[\"n\",\"x\"]]],[\"c\",\"empty\",0,[[\"n\",\"y\"]]]]],0]",
        ],
    );
}

#[test]
fn a_call_keeps_its_namespace() {
    agrees(
        "    return \\lzf_compress($this->client->_serialize($value));\n}\nfunction g()\n{\n    $b = \\Foo\\bar($s);\n    $h = new \\Foo\\Bar($s);\n    $i = \\Foo\\Bar::make($s);\n",
        &["[\"r\",4,[\"c\",\"lzf_compress\",0,[[\"c\",\"self.client._serialize\",[\"n\",\"self.client\"],[[\"n\",\"value\"]]]]]]"],
    );
    let source = "<?php\nfunction g()\n{\n    $b = \\Foo\\bar($s);\n    $h = new \\Foo\\Bar($s);\n    $i = \\Foo\\Bar::make($s);\n}\n";
    let (_, deep) = records(source);
    let g = deep.symbols.iter().find(|row| row.name == "g").expect("the function");
    for event in [
        "[\"a\",4,[\"b\"],[\"c\",\"Foo.bar\",0,[[\"n\",\"s\"]]],0]",
        "[\"a\",5,[\"h\"],[\"c\",\"Foo.Bar\",0,[[\"n\",\"s\"]]],0]",
        "[\"a\",6,[\"i\"],[\"c\",\"Foo.Bar.make\",[\"n\",\"Foo.Bar\"],[[\"n\",\"s\"]]],0]",
    ] {
        assert!(named(g).contains(event), "{event} not in {}", named(g));
    }
    assert!(g.calls.iter().all(|call| !call.path.is_empty()), "{:?}", g.calls.iter().map(|c| &c.path).collect::<Vec<_>>());
}

#[test]
fn a_typed_class_constant_and_a_set_visibility_parse() {
    let source = "<?php\nclass K\n{\n    public const int KEY = UNKNOWN;\n    const string A = 'a', B = 'b';\n    public private(set) string $name;\n    protected(set) int $n = 0;\n    public function m() { return self::KEY; }\n}\n";
    let cst = deep_integration::parse_file(source.as_bytes(), Lang::Php).expect("a PHP tree");
    assert_eq!(cst.errors, 0, "{source}");
    let (lexer, deep) = records(source);
    let verdict = pipeline::loses_in(&lexer, &deep, source);
    assert!(!verdict.lost(), "{source}: {}", verdict.detail());
}

#[test]
fn an_assignment_in_an_argument_binds_its_name() {
    agrees(
        "    list($gTable, $table) = generateMPH($map, $fast = false);\n    g($a[0] = 1, $b .= 'x');\n",
        &[
            "[\"a\",4,[\"fast\"],[\"n\",\"false\"],0]",
            "[\"a\",4,[\"gTable\",\"table\"],[\"c\",\"generateMPH\",0,[[\"n\",\"map\"],[\"n\",\"fast\"]]],0]",
            "[\"a\",5,[\"b\"],0,1]",
        ],
    );
}

#[test]
fn a_named_argument_is_a_name_inside_the_call() {
    // `hash_init("murmur3f", options: ["seed" => 42])`: the one-pass lexer reads
    // the named argument as a name inside the call, and the guard only counts
    // the atoms a call carries - the CST wrote `options` beside its call, not in
    // it, so the file fell back (php-src/ext/hash/tests/murmurhash3_seed.phpt).
    agrees(
        "    $ctx = hash_init(\"murmur3f\", options: [\"seed\" => 42]);\n",
        &[],
    );
}

#[test]
fn a_namespaced_static_chain_keeps_every_dotted_name() {
    // `Pdo\Mysql::ATTR_DIRECT_QUERY` is one dotted name to the one-pass lexer,
    // ending at its last two segments, and every segment is a name of its own:
    // the CST wrote `Pdo` and `ATTR_DIRECT_QUERY` apart and the name
    // `Mysql.ATTR_DIRECT_QUERY` was nowhere in its value
    // (php-src/ext/pdo_mysql/tests/pdo_mysql_prepare_native_column.phpt).
    agrees(
        "    $db->setAttribute(Pdo\\Mysql::ATTR_DIRECT_QUERY, 0);\n    $ev = [Io\\Poll\\Event::Read];\n",
        &["Mysql.ATTR_DIRECT_QUERY", "Event.Read"],
    );
}

#[test]
fn a_static_or_dynamic_property_is_named_without_its_sigil() {
    agrees(
        "    chdir(Extract_Phar::$temp);\n    $v = $o->$name;\n",
        &["[\"x\",4,[\"c\",\"chdir\",0,[[\"n\",\"Extract_Phar.temp\"]]]]"],
    );
}

#[test]
fn attributes_do_not_run() {
    let source = concat!(
        "<?php\n",
        "#[Attribute(Attribute::TARGET_CLASS)]\n",
        "#[AsCommand(name: 'make:session-table', aliases: ['session:table'])]\n",
        "class A\n",
        "{\n",
        "    #[Deprecated(since: '8.1')]\n",
        "    #[ZendTestPropertyAttribute($attributeShouldNotBeRead)]\n",
        "    public function f(#[Sensitive] string $x)\n",
        "    {\n",
        "        return $x;\n",
        "    }\n",
        "}\n",
    );
    let (lexer, deep) = records(source);
    let verdict = pipeline::loses_in(&lexer, &deep, source);
    assert!(!verdict.lost(), "{source}: {}", verdict.detail());
    for reader in [&lexer, &deep] {
        let class = reader.symbols.iter().find(|row| row.name == "A").expect("the class");
        assert_eq!(class.line, 4);
        let f = reader.symbols.iter().find(|row| row.name == "f").expect("the method");
        assert_eq!(f.line, 8);
        assert_eq!(f.params, vec!["x".to_string()]);
        assert!(f.calls.is_empty(), "{:?}", f.calls);
        assert_eq!(f.events, "[\"r\",10,[\"n\",\"x\"]]");
        for symbol in reader.symbols.iter().filter(|row| row.name != "f") {
            assert!(symbol.calls.is_empty(), "{}: {:?}", symbol.name, symbol.calls);
            assert!(symbol.events.is_empty(), "{}: {}", symbol.name, symbol.events);
        }
    }
}

#[test]
fn a_single_class_union_type_keeps_its_class() {
    let source = concat!(
        "<?php\n",
        "class Box {\n",
        "    public function take(\n",
        "        Arrayable|array $items,\n",
        "        \\App\\Date|string|null $when,\n",
        "        int|string|null $plain,\n",
        "        Alpha|Beta|null $ambig,\n",
        "        ?Gamma $maybe,\n",
        "        Foo|false $or_false\n",
        "    ) {\n",
        "        return $items->toArray();\n",
        "    }\n",
        "}\n",
    );
    let (lexer, deep) = records(source);
    let verdict = pipeline::loses_in(&lexer, &deep, source);
    assert!(!verdict.lost(), "{source}: {}", verdict.detail());
    for (name, expected) in [
        ("items", Some("Arrayable")),
        ("when", Some("App.Date")),
        ("maybe", Some("Gamma")),
        ("or_false", Some("Foo")),
        ("plain", None),
        ("ambig", None),
    ] {
        assert_eq!(lexer.vars.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str()), expected, "lexer var {name}");
        assert_eq!(deep.vars.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str()), expected, "deep var {name}");
    }
}

#[test]
fn assigned_typed_params_and_properties_propagate_without_leaking() {
    let source = concat!(
        "<?php\n",
        "class Service {\n",
        "    protected $encrypter;\n",
        "    protected $other;\n",
        "    protected $first;\n",
        "    protected $second;\n",
        "    protected $chained;\n",
        "    public function __construct(Encrypter $encrypter, $fallback = new Fallback()) {\n",
        "        $this->encrypter = $encrypter;\n",
        "        $this->chained = $copy = $fallback;\n",
        "        $self = $this;\n",
        "        $late = $this->lateProp;\n",
        "    }\n",
        "    public function untypedParam($encrypter) {\n",
        "        $this->other = $encrypter;\n",
        "    }\n",
        "    public function setFirst(Alpha $item) {\n",
        "        $this->first = $item;\n",
        "    }\n",
        "    public function setSecond(Beta $item) {\n",
        "        $this->second = $item;\n",
        "        $this->other .= $item;\n",
        "    }\n",
        "    private LateType $lateProp;\n",
        "}\n",
    );
    let (lexer, deep) = records(source);
    let verdict = pipeline::loses_in(&lexer, &deep, source);
    assert!(!verdict.lost(), "{source}: {}", verdict.detail());
    for (name, expected) in [
        ("self.encrypter", Some("Encrypter")),
        ("fallback", Some("Fallback")),
        ("copy", Some("Fallback")),
        ("self.chained", Some("Fallback")),
        ("self", Some("Service")),
        ("late", Some("LateType")),
        ("self.first", Some("Alpha")),
        ("self.second", Some("Beta")),
        ("self.other", None),
        ("item", None),
    ] {
        assert_eq!(lexer.vars.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str()), expected, "lexer var {name}");
        assert_eq!(deep.vars.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str()), expected, "deep var {name}");
    }
}

#[test]
fn declared_and_inferred_return_types_agree_across_readers() {
    let source = concat!(
        "<?php\n",
        "class Builder {\n",
        "    protected Repo $repo;\n",
        "    public function declared(): ?Response { return null; }\n",
        "    public function fluent() {\n",
        "        $inner = function () { return new Noise(); };\n",
        "        return $this;\n",
        "    }\n",
        "    public function make(): static { return new static(); }\n",
        "    public function factory($ok) {\n",
        "        if (!$ok) { return null; }\n",
        "        return new Product();\n",
        "    }\n",
        "    public function mixed($ok) {\n",
        "        if ($ok) { return new Alpha(); }\n",
        "        return new Beta();\n",
        "    }\n",
        "    public function scalar(): int|string|null { return 1; }\n",
        "    public function useLocal() {\n",
        "        $p = $this->factory(true);\n",
        "        return $p;\n",
        "    }\n",
        "}\n",
        "function collect($items) { return new Collection($items); }\n",
    );
    let (lexer, deep) = records(source);
    let verdict = pipeline::loses_in(&lexer, &deep, source);
    assert!(!verdict.lost(), "{source}: {}", verdict.detail());
    for (name, expected) in [
        ("Builder.repo", Some("Repo")),
        ("returns Builder.declared", Some("Response")),
        ("returns Builder.fluent", Some("self")),
        ("returns Builder.make", Some("self")),
        ("returns Builder.factory", Some("Product")),
        ("returns Builder.mixed", None),
        ("returns Builder.scalar", None),
        ("returns Builder.useLocal", Some("Product")),
        ("p", Some("Product")),
        ("returns collect", Some("Collection")),
    ] {
        assert_eq!(lexer.vars.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str()), expected, "lexer var {name}");
        assert_eq!(deep.vars.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str()), expected, "deep var {name}");
    }
}
