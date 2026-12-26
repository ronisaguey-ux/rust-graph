//! PHP values the one-pass lexer reads as calls or names, and the CST read as
//! a constant or a merge of words.
//!
//! - `array('k' => $v)` is a call named `array` over the element values
//!   (php-src zip/examples/addglob.php:7, `$options = array(...)`).
//! - `(int) ($argv[1] ?? 2048)` calls the parenthesised name `int`, and
//!   `(int) $x` sets it beside its operand (php-src hash/bench.php:6).
//! - `"zip://$name#$file"` is the merge of the names written in it
//!   (php-src zip/examples/encryption.php:47).
//! - `isset`, `empty` and `unset` are calls named after the keyword
//!   (php-src mbstring/ucgendat/ucgendat.php:517).
//! - `\lzf_compress(...)` calls the last segment of the namespaced name; the
//!   CST took the leading `\` for the callee and recorded a call with no name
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
fn an_array_expression_is_a_call_over_its_values() {
    agrees(
        "    $a = array('remove_path' => '/home', 'add_path' => 'images/');\n    $b = array('k' => $x, 'j' => g($y));\n    $c = array($x => $y);\n    $d = array();\n",
        &[
            "[\"a\",4,[\"a\"],[\"c\",\"array\",0,[0,0]],0]",
            "[\"a\",5,[\"b\"],[\"c\",\"array\",0,[[\"n\",\"x\"],[\"c\",\"g\",0,[[\"n\",\"y\"]]]]],0]",
            "[\"a\",6,[\"c\"],[\"c\",\"array\",0,[[\"n\",\"y\"]]],0]",
            "[\"a\",7,[\"d\"],[\"c\",\"array\",0,[]],0]",
        ],
    );
}

#[test]
fn a_cast_calls_or_sits_beside_its_type() {
    agrees(
        "    $data = str_repeat(\"\\x00\", (int) ($argv[1] ?? 2048));\n    $s = (string) ($y);\n    $d = (int) $x;\n",
        &[
            "[\"c\",\".call\",[\"n\",\"int\"],",
            "[\"a\",5,[\"s\"],[\"c\",\".call\",[\"n\",\"string\"],[[\"n\",\"y\"]]],0]",
            "[\"a\",6,[\"d\"],[\"m\",[[\"n\",\"int\"],[\"n\",\"x\"]]],0]",
        ],
    );
}

#[test]
fn a_double_quoted_string_is_the_names_written_in_it() {
    agrees(
        "    $text = file_get_contents(\"zip://$name#$file\", false, $ctx);\n    $a = \"x {$o->p} $this->q\";\n    $b = \"x ${v} \\$no $1\";\n    $c = 'single $x';\n",
        &[
            "[\"m\",[[\"n\",\"name\"],[\"n\",\"file\"]]]",
            "[\"a\",5,[\"a\"],[\"m\",[[\"n\",\"o\"],[\"n\",\"self\"]]],0]",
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
fn a_namespaced_call_calls_its_last_segment() {
    agrees(
        "    return \\lzf_compress($this->client->_serialize($value));\n}\nfunction g()\n{\n    $b = \\Foo\\bar($s);\n    $h = new \\Foo\\Bar($s);\n    $i = \\Foo\\Bar::make($s);\n",
        &["[\"r\",4,[\"c\",\"lzf_compress\",0,[[\"c\",\"self.client._serialize\",[\"n\",\"self.client\"],[[\"n\",\"value\"]]]]]]"],
    );
    let source = "<?php\nfunction g()\n{\n    $b = \\Foo\\bar($s);\n    $h = new \\Foo\\Bar($s);\n    $i = \\Foo\\Bar::make($s);\n}\n";
    let (_, deep) = records(source);
    let g = deep.symbols.iter().find(|row| row.name == "g").expect("the function");
    for event in [
        "[\"a\",4,[\"b\"],[\"m\",[[\"n\",\"Foo\"],[\"c\",\"bar\",0,[[\"n\",\"s\"]]]]],0]",
        "[\"a\",5,[\"h\"],[\"m\",[[\"n\",\"Foo\"],[\"c\",\"Bar\",0,[[\"n\",\"s\"]]]]],0]",
        "[\"a\",6,[\"i\"],[\"m\",[[\"n\",\"Foo\"],[\"c\",\"Bar.make\",[\"n\",\"Bar\"],[[\"n\",\"s\"]]]]],0]",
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
fn an_assignment_in_an_argument_is_the_keyword_form() {
    agrees(
        "    list($gTable, $table) = generateMPH($map, $fast = false);\n    g($a[0] = 1, $b .= 'x');\n",
        &["[\"x\",4,[\"c\",\"generateMPH\",0,[[\"n\",\"map\"],[\"k\",\"fast\",[\"n\",\"false\"]]]]]"],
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
