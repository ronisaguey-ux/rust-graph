//! What both PHP readers write: the token reader and the CST walk build
//! one tree, and one writer records it.
//!
//! Run with `cargo test --features "deep parser" --test facts_php_readers`.
#![cfg(all(feature = "deep", feature = "parser"))]

use std::process::Command;

/// The rows of the graph of `files`, read by `reader`. The default reader
/// compares both and falls back to the tokens if the tree lost a fact.
fn build(name: &str, files: &[(&str, &str)], reader: Option<&str>) -> String {
    let folder = format!("rg-php-{}-{name}{}", std::process::id(), reader.unwrap_or("--both"));
    let dir = std::env::temp_dir().join(folder);
    std::fs::create_dir_all(&dir).expect("a temporary directory");
    for (file, body) in files {
        let path = dir.join(file);
        std::fs::create_dir_all(path.parent().expect("a folder")).expect("the folder of the sample");
        std::fs::write(path, body).expect("the sample is written");
    }
    let out = Command::new(env!("CARGO_BIN_EXE_rust-graph"))
        .args(["build", dir.to_str().expect("a UTF-8 path"), "--no-cache", "--stdout"])
        .args(reader)
        .env("RG_AUDIT", "1")
        .output()
        .expect("the binary runs");
    std::fs::remove_dir_all(&dir).expect("the directory is removed");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8(out.stdout).expect("UTF-8 output")
}

/// The CST reader is chosen for `files`, both readers write `facts`, and
/// neither writes one of `absent`.
#[track_caller]
fn all(name: &str, files: &[(&str, &str)], facts: &[&str], absent: &[&str]) {
    let audited = build(name, files, None);
    assert!(audited.contains(r#""fallbacks":0"#), "{name} falls back:\n{audited}");
    for reader in ["--lexer", "--deep"] {
        let graph = build(name, files, Some(reader));
        for fact in facts {
            assert!(graph.contains(fact), "{reader} writes no {fact} in:\n{graph}");
        }
        for fact in absent {
            assert!(!graph.contains(fact), "{reader} writes {fact} in:\n{graph}");
        }
    }
}

#[track_caller]
fn both(name: &str, body: &str, facts: &[&str], absent: &[&str]) {
    all(name, &[("a.php", body)], facts, absent);
}

#[test]
fn a_call_goes_by_its_namespace() {
    let user = "<?php\nnamespace App\\Models;\nuse App\\Support\\Saves;\nclass User extends Base { use Saves; public static function make() { return new static; } }\nabstract class Base { public function __construct($a) {} public function touch() { return $this->save(); } }\n";
    let saves = "<?php\nnamespace App\\Support;\ntrait Saves { public function save() { return slug($this); } }\nfunction slug($x) { return strtolower($x); }\n";
    let old = "<?php\nclass User { function save() {} }\nfunction helper($value) { return $value(1); }\nfunction value($value) { return $value; }\n";
    let body = r##"<?php
namespace App\Http;
use App\Models\User as U;
use function App\Support\slug;
use Vendor\Thing;
require_once __DIR__ . "/lib/user.php";
class C extends U {
  private U $u;
  public function __construct($a) { parent::__construct($a); }
  function run($cb, $value) {
    $this->u->touch();
    $this->save();
    parent::save();
    $f = function ($q) { return $this->touch($q); };
    $f(1);
    $cb(2);
    $value(3);
    value($value);
    \helper(4);
    slug(5);
    U::make();
    (new U(6))->save();
    $x = new U(7);
    $x->touch();
    Thing::go();
    \App\Models\User::make();
    new \User;
    $value->save();
    $this->nope();
  }
}
"##;
    let files = [("Http/C.php", body), ("Http/lib/user.php", old), ("Models/User.php", user), ("Support/Saves.php", saves)];
    let facts = [
        r#"["super.__construct",9,"Models/User.php:Base.__construct",null,0]"#,
        r#"["self.u.touch",11,"Models/User.php:Base.touch",null,0]"#,
        r#"["self.save",12,"Support/Saves.php:Saves.save",null,0]"#,
        r#"["super.save",13,"Support/Saves.php:Saves.save",null,0]"#,
        r#"["self.touch",14,"Models/User.php:Base.touch",null,0]"#,
        r#"["$f",15,"Http/C.php:f",null,0]"#,
        r#"["$cb",16,null,null,0]"#,
        r#"["$value",17,null,null,0]"#,
        r#"["value",18,"Http/lib/user.php:value",null,0]"#,
        r#"["helper",19,"Http/lib/user.php:helper",null,0]"#,
        r#"["slug",20,"Support/Saves.php:slug",null,0]"#,
        r#"["U.make",21,"Models/User.php:User.make",null,0]"#,
        r#"["U().save",22,"Support/Saves.php:Saves.save",null,0]"#,
        r#"["x.touch",24,"Models/User.php:Base.touch",null,0]"#,
        r#"["Thing.go",25,null,"Vendor.Thing.go",0]"#,
        r#"["App.Models.User.make",26,"Models/User.php:User.make",null,0]"#,
        r#"["User",27,"Http/lib/user.php:User",null,1]"#,
        r#"["value.save",28,null,null,0]"#,
        r#"["self.nope",29,null,null,0]"#,
        // `save` is a method of the class below, which `Base` cannot name.
        r#"["self.save",5,null,null,0]"#,
        r#"["strtolower",4,null,null,0]"#,
    ];
    all("names", &files, &facts, &[]);
}

#[test]
fn a_file_may_hold_more_than_one_namespace_and_class() {
    let body = r##"<?php
namespace {
  function roll($n) { return $n; }
}
namespace Dice {
  class Cup {
    function shake() { return array_map(function ($d) { return $this->turn($d); }, $this->dice); }
    function turn($d) { return new class { function turn($d) { return roll($d); } }; }
  }
  function roll($n) { return $n; }
}
"##;
    let user = "<?php\nuse function Dice\\roll as cast;\nroll(1);\ncast(2);\n";
    let facts = [
        r#"["self.turn",7,"dice.php:Cup.turn",null,0]"#,
        r#"["roll",3,"dice.php:roll",null,0]"#,
        r#"["roll",8,"dice.php:roll@10",null,0]"#,
        r#"["cast",4,"dice.php:roll@10",null,0]"#,
    ];
    all("spaces", &[("dice.php", body), ("use.php", user)], &facts, &[]);
}

#[test]
fn a_branch_without_braces_goes_on() {
    let body = r##"<?php
function f($a) {
  if ($a > 1) one($a); elseif ($a) two(); else three($b = 4);
  if ($a): four(); elseif (five($a)): six(); else: seven(); endif;
  while ($a--) eight();
  foreach ($a as $k => [$x, 'y' => $y]) nine($k);
  for ($i = 0; $i < 3; $i++): ten(); endfor;
  do eleven(); while (twelve());
  return $a ?: thirteen(...);
}
"##;
    let calls = [
        ("one", 3), ("two", 3), ("three", 3), ("four", 4), ("five", 4), ("six", 4), ("seven", 4),
        ("eight", 5), ("nine", 6), ("ten", 7), ("eleven", 8), ("twelve", 8),
    ];
    let calls: Vec<String> = calls.iter().map(|(name, line)| format!(r#"["{name}",{line},null,null,0]"#)).collect();
    let facts: Vec<&str> = calls.iter().map(String::as_str).chain([r#"["a",3,["b"],0,0]"#, r#"["a",7,["i"],"#]).collect();
    // `thirteen(...)` is the function and no call of it.
    both("branches", body, &facts, &[r#"["thirteen",9"#]);
}

#[test]
fn what_is_outside_of_the_tags_is_no_code() {
    let body = "<html> if (a) { nope(); }\n<?php if (one($a)): ?>\n  <b>nope(1)</b> <?= two($a) ?>\n<?php else: ?>\n  it's\n<?php endif; three(<<<X\n  four() {$o->five(6)} ?>\n  X);\n// ?> nope()\n<?php # seven() ?>\n<?xml nope() ?>\n<?\neight();";
    let facts = [r#"["one",2,null,null,0]"#, r#"["two",3,null,null,0]"#, r#"["three",6,null,null,0]"#, r#"["o.five",7,null,null,0]"#, r#"["eight",13,null,null,0]"#];
    both("html", body, &facts, &[r#"["nope""#, r#"["four""#, r#"["seven""#]);
}

#[test]
fn the_members_of_a_type_are_symbols() {
    let body = r##"<?php
#[Attribute]
abstract class Shape implements HasArea {
  use Loggable, Other { Loggable::log as protected note; }
  const SIDES = 4;
  public function __construct(private readonly int $x, protected ?Pen $pen = null) {}
  abstract protected function area(): float;
  private static function make(int ...$xs): static { return new static(...$xs); }
}
interface HasArea { public function area(): float; }
enum Suit: string { case Hearts = 'h'; public function color() { return self::Hearts; } }
"##;
    let facts = [
        r#""name":"Shape","owner":"","file":"a.php","line":3,"end_line":9,"kind":"class","lang":"PHP""#,
        r#""name":"__construct","owner":"Shape","file":"a.php","line":6,"end_line":6,"kind":"function","lang":"PHP","params":["x","pen"]"#,
        r#""name":"area","owner":"Shape","file":"a.php","line":7"#,
        r#""name":"make","owner":"Shape","file":"a.php","line":8,"end_line":8,"kind":"function","lang":"PHP","params":["xs"]"#,
        r#""name":"area","owner":"HasArea","file":"a.php","line":10"#,
        r#""name":"Suit","owner":"","file":"a.php","line":11,"end_line":11,"kind":"class""#,
        r#""name":"color","owner":"Suit""#,
        r#"["a",6,["self.x"],["n","x"],0]"#,
        r#"["a",6,["self.pen"],["n","pen"],0]"#,
    ];
    both("members", body, &facts, &[]);
}

#[test]
fn a_global_namespace_block_resets_a_preceding_named_namespace() {
    let stub = r##"<?php
namespace Openssl {
  final class Psk {}
  function encrypt($x) { return $x; }
}
namespace {
  function openssl_encrypt($data, $cipher) { return $data; }
  final class OpenSSLCertificate {}
}
"##;
    let caller = r##"<?php
namespace App\Encryption;
use Openssl\Psk;
class Encrypter {
  public function encrypt($value) {
    $psk = new Psk();
    $cert = new \OpenSSLCertificate();
    return openssl_encrypt($value, 'aes-256-cbc');
  }
}
"##;
    let facts = [
        r#"["Psk",6,"openssl.stub.php:Psk",null,1]"#,
        r#"["OpenSSLCertificate",7,"openssl.stub.php:OpenSSLCertificate",null,1]"#,
        r#"["openssl_encrypt",8,"openssl.stub.php:openssl_encrypt",null,0]"#,
    ];
    all("global_ns_reset", &[("openssl.stub.php", stub), ("Encrypter.php", caller)], &facts, &[]);
}

#[test]
fn untyped_property_assigned_from_typed_parameter_resolves_calls() {
    let encrypter = r##"<?php
namespace App\Crypto;
class Encrypter {
  public function decrypt($payload) { return $payload; }
}
"##;
    let middleware = r##"<?php
namespace App\Http;
use App\Crypto\Encrypter;
class EncryptCookies {
  protected $encrypter;
  public function beforeCtor($cookie) {
    return $this->encrypter->decrypt($cookie);
  }
  public function __construct(Encrypter $encrypter) {
    $this->encrypter = $encrypter;
  }
  public function handle($cookie) {
    $e = $this->encrypter;
    return $this->encrypter->decrypt($e->decrypt($cookie));
  }
}
"##;
    let facts = [
        r#"["self.encrypter.decrypt",7,"Crypto/Encrypter.php:Encrypter.decrypt",null,0]"#,
        r#"["self.encrypter.decrypt",14,"Crypto/Encrypter.php:Encrypter.decrypt",null,0]"#,
        r#"["e.decrypt",14,"Crypto/Encrypter.php:Encrypter.decrypt",null,0]"#,
    ];
    all("prop_param_propagation", &[("Crypto/Encrypter.php", encrypter), ("Http/EncryptCookies.php", middleware)], &facts, &[]);
}

#[test]
fn return_types_fluent_chains_and_inherited_properties_resolve_cross_file() {
    let collection = r##"<?php
namespace App\Support;
class Collection {
  public function filter() { return new static(); }
  public function first() { return null; }
}
function collect($items) { return new Collection($items); }
"##;
    let base = r##"<?php
namespace App\Core;
class Container {
  public function make($id) { return $id; }
}
class Response {
  public function withStatus($code) { return $this; }
  public function send() { return 1; }
}
abstract class Manager {
  protected $container;
  public function __construct(Container $container) {
    $this->container = $container;
  }
  public function tap() { return $this; }
  abstract public function inspect(): Response;
}
"##;
    let child = r##"<?php
namespace App\Http;
use App\Core\Manager;
use function App\Support\collect;
class CacheManager extends Manager {
  public function flush() { return 1; }
  public function inspect(): \App\Core\Response { return new \App\Core\Response(); }
  public function run($items) {
    collect($items)->filter()->first();
    $this->tap()->flush();
    $this->inspect()->withStatus(200)->send();
    $this->container->make('cache');
  }
}
"##;
    let facts = [
        r#"["collect",9,"Support/Collection.php:collect",null,0]"#,
        r#"[".filter",9,"Support/Collection.php:Collection.filter",null,0]"#,
        r#"[".first",9,"Support/Collection.php:Collection.first",null,0]"#,
        r#"["self.tap",10,"Core/Base.php:Manager.tap",null,0]"#,
        r#"[".flush",10,"Http/CacheManager.php:CacheManager.flush",null,0]"#,
        r#"["self.inspect",11,"Http/CacheManager.php:CacheManager.inspect",null,0]"#,
        r#"[".withStatus",11,"Core/Base.php:Response.withStatus",null,0]"#,
        r#"[".send",11,"Core/Base.php:Response.send",null,0]"#,
        r#"["self.container.make",12,"Core/Base.php:Container.make",null,0]"#,
    ];
    all(
        "php_returns_and_inherited_props",
        &[
            ("Support/Collection.php", collection),
            ("Core/Base.php", base),
            ("Http/CacheManager.php", child),
        ],
        &facts,
        &[],
    );
}
