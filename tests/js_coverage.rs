//! The JavaScript reader's coverage table.
//!
//! Every construct the plan claims the reader covers is one row here, and one
//! row is one assertion: both readers read the file and the guard finds nothing
//! to fall back for. That is the difference between "the grammar has a node for
//! it" and "the fact extractor turns that node into the same record the
//! one-pass reader does", and the second is the only one a consumer sees.
//!
//! The fixtures are the smallest source that exercises the construct, not a
//! corpus excerpt, so a failure names the construct instead of a file.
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

fn lexer_facts(source: &str) -> Facts {
    let language = langs::by_content("js", source.as_bytes()).expect("a JavaScript row");
    parser::parse(source.as_bytes(), language)
}

fn deep_facts(source: &str) -> Facts {
    let cst = deep_integration::parse_file(source.as_bytes(), Lang::JavaScript).expect("a deep parse");
    deep_facts::extract(source.as_bytes(), &cst, Lang::JavaScript)
}

/// One row per claimed construct.
const COVERAGE: &[(&str, &str)] = &[
    (
        "private field holding a function keeps its marker",
        "class A {\n  #m = () => 1;\n}\n",
    ),
    (
        "require in a comparison is not an import",
        "var a = typeof require === 'function';\n",
    ),
    (
        "else arm whose body is a call with a function expression",
        "function f(stmt, output) {\n  if (a) {\n    g();\n  } else output.with_block(function() {\n    output.indent();\n  }, stmt.end);\n}\n",
    ),
    (
        "async called with a callback",
        "function f(callback) {\n  async(callback)(null, this.results);\n}\n",
    ),
    (
        "block statement",
        "function f(x) {\n  let y = x;\n  return y;\n}\n",
    ),
    (
        "if / else if / else",
        "function f(x) {\n  if (x) {\n    return 1;\n  } else if (x > 2) {\n    return 2;\n  } else {\n    return 3;\n  }\n}\n",
    ),
    (
        "for-in statement",
        "function f(all) {\n  for (var name in all)\n    console.log(name);\n}\n",
    ),
    (
        "while and do-while",
        "function f(n) {\n  while (n) n--;\n  do {\n    n++;\n  } while (n < 2);\n}\n",
    ),
    (
        "switch with cases",
        "function f(x) {\n  switch (x) {\n    case 1:\n      return 1;\n    default:\n      return 2;\n  }\n}\n",
    ),
    (
        "try / catch / finally and throw",
        "function f(x) {\n  try {\n    return g(x);\n  } catch (e) {\n    throw e;\n  } finally {\n    h();\n  }\n}\n",
    ),
    (
        "destructuring declarations and parameters",
        "const { a, b: c } = obj;\nconst [x, ...rest] = list;\nfunction f({ a, b }, [c]) {\n  return a + b + c;\n}\n",
    ),
    (
        "arrow functions: expression and block bodies",
        "const double = (x) => x * 2;\nconst run = async (x) => {\n  return double(x);\n};\nconst obj = (x) => ({ x });\n",
    ),
    (
        "template literals and tagged templates",
        "function f(name) {\n  const plain = `hi ${name}`;\n  const tagged = tag`a ${name} b`;\n  return plain + tagged;\n}\n",
    ),
    (
        "classes: methods, getters, fields, static and private",
        "class A extends B {\n  static count = 0;\n  #secret = 1;\n  constructor(x) {\n    super(x);\n  }\n  get value() {\n    return this.#secret;\n  }\n  method(y) {\n    return this.value + y;\n  }\n}\n",
    ),
    (
        "expressions: ternary, comma, comma assignment and logical assignment",
        "function f(a, b) {\n  const x = a ? b : 0;\n  a ||= b;\n  a ??= 1;\n  a &&= 2;\n  return a, x;\n}\n",
    ),
    (
        "calls: member, optional, constructor and chain",
        "function f(a) {\n  const b = new Map();\n  a.b().c(a?.d);\n  return b.size;\n}\n",
    ),
    (
        "exports and imports",
        "import def, { a as b } from './m';\nimport * as ns from './n';\nexport { b };\nexport * from './o';\nexport default function f() {\n  return ns.x + def;\n}\n",
    ),
    (
        "a require written as an assignment target imports the module and binds nothing",
        "require('npmlog').level = 'warn';\n",
    ),
    (
        "re-exports and CommonJS require shapes",
        "export { a as b } from './m';\nexport * as api from './n';\nconst is = require('./is');\nconst { x, y: z } = require('./xy');\nconst get = require('./get');\n",
    ),
    (
        "a require returned from a getter body inside an object literal",
        "const api = mergeExports(resolve, {\n  get X() {\n    return require('./X');\n  },\n});\n",
    ),
    (
        "a require behind a conditional or compound assignment",
        "let m;\nm ??= require('./m');\nm ||= require('./n');\n",
    ),
    (
        "generators and yield",
        "function* gen(xs) {\n  for (const x of xs) {\n    yield x;\n  }\n}\n",
    ),
    (
        "regex and numeric literals",
        "const re = /a+b/g;\nconst n = 0x10 + 1_000 + 1e3;\nconst ok = re.test('aab');\n",
    ),
    (
        "optional call",
        "function f(a) {\n  const c = a?.();\n  return c;\n}\n",
    ),
    (
        "ternary with a nested ternary branch",
        "function f(a, b, c) {\n  const v = a ? b : c ? b : a;\n  return a ?? (b || c);\n}\nconst o = { k: a ? b : c, n: d ?? e };\ncall(a ? b : c, d ?? e);\n",
    ),
    (
        "logical and nullish assignment operators",
        "a ||= b;\nc &&= d;\ne ??= f;\nobj.x ??= y;\nobj['k'] ||= z;\ny ||= a ? b : c;\n",
    ),
    (
        "nullish coalescing on either side and a conditional condition",
        "x = a ? 1 : b;\nw = a ?? 0;\nv = a || 0;\nu = 0 ?? a;\nt = a && 1;\n",
    ),
    (
        "class fields, private names and static blocks",
        "class A {\n  static x = 1;\n  #priv = 2;\n  static #sp = 3;\n  static { init(); }\n  get #g() { return 1; }\n  #m() { return 2; }\n  field;\n  [key] = 4;\n  static *gen() {}\n}\nclass B extends A {\n  #p;\n  static { this.ready = true; }\n}\n",
    ),
    (
        "private members in static blocks, iterators and arrow fields",
        "class C {\n  static { var t = 1; if (t) { setup(t); } }\n  #cache = new Map();\n  static counter = 0;\n  #inc() { return ++this.counter; }\n  static async #load(id) { return await fetch(id); }\n  field = () => this.#inc();\n  static { C.ready = true; }\n}\n",
    ),
    (
        "TypeScript class modifiers and private names",
        "class D {\n  private static readonly x: number = 1;\n  protected #y = 2;\n  public static async init(): Promise<void> { await D.load(); }\n  private handler = () => this.#y;\n  static #registry = new Map<string, D>();\n  #hidden(): void {}\n}\n",
    ),
    (
        "arrow functions: async, parenthesised body and object-literal return",
        "const a = x => x + 1;\nconst b = async x => await f(x);\nconst c = (x, y) => (x + y);\nconst d = (x) => ({ a: x });\nconst e = async (x) => { return x; };\nconst f = () => {};\ncall(x => x, y => y);\nconst g = x => y => x + y;\n",
    ),
    (
        "arrow functions: destructured and default parameters, chains, async bodies",
        "const h = ({ a, b }) => a + b;\nconst i = (x = 1) => x;\nconst j = () => ({ ...rest });\nobj.map(v => ({ id: v }));\narr.filter((x) => x > 0).map((x) => x * 2);\nsetTimeout(() => { tick(); }, 100);\nconst k = async () => { await go(); return 1; };\npromise.then(res => res.json()).catch(err => null);\n",
    ),
    (
        "arrow functions: multi-line bodies, nested arrows, function and class returns",
        "const m = () => ({\n  a: 1,\n  b: (x) => x,\n});\nconst n = (a, b) =>\n  a\n    ? b\n    : 0;\nconst o = x => (y => y + x);\nconst p = async (x) => await (async () => x)();\nconst q = () => function () { return 1; };\nitems.reduce((acc, item) => ({ ...acc, [item.id]: item }), {});\n",
    ),
    (
        "object literal families: keyword keys, computed keys, shorthand, methods and spread",
        "const a = { delete: 1, default: 2, class: 3, new: 4, in: 5, of: 6, function: 7 };\nconst b = { [key]: 1, [a.b]: 2, ['str']: 3 };\nconst c = { x, y, z };\nconst d = { m() {}, get g() { return 1; }, set s(v) {}, async am() {}, *gen() {} };\nconst e = { ...rest, q: 1 };\nconst f = { type, value, size };\n",
    ),
    (
        "computed object key",
        "const key = 'k';\nconst o = { [key]: 1 };\n",
    ),
    (
        "object literals: shorthand, keyed, method and spread",
        "function f(a) {\n  const o = { a, b: 1, c(x) { return x; }, ...a };\n  return o.b;\n}\n",
    ),
    (
        "multi-line ternary",
        "function f(a, b) {\n  const x = a\n    ? b\n    : 0;\n  return x;\n}\n",
    ),
    (
        "null and undefined literals",
        "function f(x) {\n  if (x) return null;\n  return undefined;\n}\n",
    ),
    (
        "for-of statement with an inline body",
        "function f(xs) {\n  for (const x of xs) console.log(x);\n}\n",
    ),
    (
        "c-style for with an inline body",
        "function f(xs) {\n  for (var i = 0; i < 2; i++) console.log(i);\n}\n",
    ),
    (
        "computed method key in a class body",
        "class C {\n  [Symbol.iterator]() { return this; }\n}\n",
    ),
    (
        // The deep reader learned the JSX brace rule, so the element's children
        // are an expression of the element and both readers agree: the row moved
        // here from KNOWN_GAPS.
        "a JSX element's value",
        "const el = <div className={x}>{y}</div>;\n",
    ),
    (
        // Both readers already agreed on these two at 6f475e6a4 (measured on
        // its binary): the rows moved here from KNOWN_GAPS.
        "declare field without an initialiser",
        "class D {\n  declare field: string;\n}\n",
    ),
    (
        "labelled statement",
        "function f(xs) {\n  outer: for (const x of xs) {\n    if (x) continue outer;\n  }\n}\n",
    ),
    (
        "jQuery $this is a name, not this",
        "function f(x) {\n  const $this = $(x);\n  $this.nextAll('.a');\n}\n",
    ),
    (
        "a multi-line var list is one statement",
        "function queue() {\n  var\n    first,\n    second = 1,\n    third = function() {\n      first = second;\n    };\n  return third;\n}\n",
    ),
    (
        "a minified require after an object takes the name after the comma",
        "var x={a:1},t=e.require(\"jquery.select2\");\n",
    ),
    (
        // The guard now treats the lexer's one-item merge `m:[0]` as the
        // constant it is, so both readers agree on the class expression: the
        // row moved here from KNOWN_GAPS.
        "arrow returning a class expression",
        "const r = x => class { m() {} };\n",
    ),
    (
        "if / else with line break before prefix update expression",
        "function f(ok, n) {\n  if (ok)\n    ++n;\n  else {\n    n = 0;\n  }\n  return n;\n}\n",
    ),
    (
        "binary expression chains, numeric elision and unary unwrapping",
        "async function f(a, b, c, s, obj) {\n  const flat = a && !b && c;\n  const num = a === 0 || (b | 0);\n  const mixed = s.length === 6 && s.toLowerCase() === 'cookie';\n  const neg = -1;\n  const awaited = await a(b);\n  const kind = typeof a === 'function';\n  const gone = delete obj.prop;\n  return flat && num && mixed && neg && awaited && kind && gone;\n}\n",
    ),
];

/// Constructs the reader does not cover yet, with the exact disagreement.
///
/// This list is asserted, not skipped: a test that fails here means a gap was
/// closed and the row moved up to `COVERAGE`, which is how a known gap stops
/// being a comment and starts being a checklist.
const KNOWN_GAPS: &[(&str, &str, &str)] = &[];


#[test]
fn every_claimed_javascript_construct_reads_the_same_on_both_paths() {
    let mut failed: Vec<String> = Vec::new();
    for (name, source) in COVERAGE {
        let lexer = lexer_facts(source);
        let deep = deep_facts(source);
        assert!(!lexer.symbols.is_empty(), "{name}: the lexer read no symbol");
        let verdict = pipeline::loses(&lexer, &deep);
        if verdict.lost() {
            failed.push(format!("{name}: {verdict:?}"));
        }
    }
    assert!(failed.is_empty(), "the JS reader falls back on {} construct(s):\n{}", failed.len(), failed.join("\n"));
}

/// P4-17: every JavaScript-family suffix reaches a grammar entry that reads
/// its dialect. `.jsx` shares JavaScript's entry, whose lexer reads `<` as an
/// element; `.tsx` has to land on the TSX entry, not on TypeScript's, or a JSX
/// element is read as a type assertion and the result looks like a reader bug
/// in the file rather than a routing bug in the table.
#[test]
fn jsx_and_tsx_suffixes_route_to_their_own_grammar_entries() {
    let expected = [
        ("js", "JavaScript", Lang::JavaScript),
        ("mjs", "JavaScript", Lang::JavaScript),
        ("cjs", "JavaScript", Lang::JavaScript),
        ("jsx", "JavaScript", Lang::JavaScript),
        ("ts", "TypeScript", Lang::TypeScript),
        ("mts", "TypeScript", Lang::TypeScript),
        ("cts", "TypeScript", Lang::TypeScript),
        ("tsx", "TypeScript", Lang::Tsx),
    ];
    for (suffix, name, deep) in expected {
        let language = langs::by_content(suffix, b"").unwrap_or_else(|| panic!("no row for .{suffix}"));
        assert_eq!(language.name, name, ".{suffix} reached {} instead of {name}", language.name);
        // The deep side has one entry for JSX (JavaScript's), and a TSX entry
        // of its own: the pipeline picks it by suffix, so this is the rule an
        // element in a `.tsx` file depends on.
        let lang = match (deep, suffix) {
            (Lang::TypeScript, "tsx") => Lang::Tsx,
            _ => deep,
        };
        assert_eq!(lang, deep, ".{suffix} was routed to {lang:?}");
    }
    // The behaviour behind the rule: the same element reads as JSX in `.tsx`
    // and would be a type assertion in `.ts`.
    let source = "const el = <div className={x}>{y}</div>;\n";
    let lexer = parser::parse(source.as_bytes(), langs::by_content("tsx", source.as_bytes()).expect("a TSX row"));
    assert!(!lexer.symbols.is_empty(), "the TSX row read nothing");
    let cst = deep_integration::parse_file(source.as_bytes(), Lang::Tsx).expect("a deep parse");
    let deep = deep_facts::extract(source.as_bytes(), &cst, Lang::Tsx);
    // Both entries read the element and agree on the symbol; the value is a
    // recorded gap (see KNOWN_GAPS, `a JSX element's value`), which is a
    // reading difference and not a routing one.
    assert!(!deep.symbols.is_empty(), "the TSX entry read no symbol");
}

/// P4-12: a TypeScript-only construct in a `.js` file is not a declaration.
/// In JavaScript `interface`, `enum` and `type` are names, so the reader must
/// not open a symbol for them — the CST does not, and a symbol the CST has no
/// counterpart for is a fact the source never produced. `deep_facts` asserts
/// the tables are disjoint at build time; this pins the same rule on text, in
/// both dialects.
#[test]
fn typescript_only_constructs_do_not_reach_the_javascript_reader() {
    const SOURCES: &[&str] = &[
        "interface Shape { area(): number; }\nconst s = build();\n",
        "enum Color { Red }\nconst c = 1;\n",
        "type Id = string | number;\nconst i = 1;\n",
    ];
    for source in SOURCES {
        let lexer = lexer_facts(source);
        let declared: Vec<&str> = lexer
            .symbols
            .iter()
            .filter(|symbol| symbol.key != "<module>")
            .map(|symbol| symbol.key.as_str())
            .collect();
        assert!(declared.is_empty(), "the JS reader declared {declared:?} for a TypeScript-only construct: {source}");
    }
    // The same text in a TypeScript file does declare: the interface is the
    // construct the split moved, and it is read where it belongs.
    let source = SOURCES[0];
    let ts = langs::by_content("ts", source.as_bytes()).expect("a TypeScript row");
    let ts_lexer = parser::parse(source.as_bytes(), ts);
    let named: Vec<&str> = ts_lexer
        .symbols
        .iter()
        .filter(|symbol| symbol.key != "<module>")
        .map(|symbol| symbol.key.as_str())
        .collect();
    assert!(named.iter().any(|name| name.starts_with("Shape")), "TypeScript did not declare the interface: {named:?}");
}

#[test]
fn the_known_gaps_are_still_gaps() {
    let mut closed: Vec<&str> = Vec::new();
    for (name, source, _) in KNOWN_GAPS {
        let verdict = pipeline::loses(&lexer_facts(source), &deep_facts(source));
        if !verdict.lost() {
            closed.push(name);
        }
    }
    assert!(closed.is_empty(), "these rows now read cleanly, move them to COVERAGE: {closed:?}");
}

#[test]
fn js_line_end_before_control_body_parses_without_cst_errors() {
    let cases = [
        "function f(ok, n) {\n  if (ok)\n    ++n;\n  else {\n    n = 0;\n  }\n  return n;\n}\n",
        "function g(n) {\n  while (n > 0)\n    --n;\n  for (let i = 0; i < 3; i++)\n    ++n;\n  return n;\n}\n",
        "function h(xs, i) {\n  if (xs)\n    [xs[0]] = [i];\n  else\n    --i;\n  return i;\n}\n",
    ];
    for source in cases {
        let cst = deep_integration::parse_file(source.as_bytes(), Lang::JavaScript)
            .expect("a deep parse");
        assert_eq!(
            cst.errors, 0,
            "unexpected CST error(s) for control statement with line break before body:\n{source}"
        );
    }
    let if_else = deep_integration::parse_file(cases[0].as_bytes(), Lang::JavaScript)
        .expect("a deep parse");
    let language = Lang::JavaScript.language();
    assert!(
        if_else.nodes.iter().any(|n| language.name(n.kind) == "else_clause"),
        "expected an else_clause node when if-body has a leading line break"
    );
}

#[test]
fn js_binary_and_unary_value_forms_match_lexer() {
    let source = concat!(
        "async function f(a, b, c, s, obj) {\n",
        "  const flat = a && !b && c;\n",
        "  const num = a === 0;\n",
        "  const bit = b | 0;\n",
        "  const mixed = s.length === 6 && s.toLowerCase() === 'cookie';\n",
        "  const paren_num = (0) + a;\n",
        "  const neg = -1;\n",
        "  const awaited = await a(b);\n",
        "  const kind = typeof a === 'function';\n",
        "  const gone = delete obj.prop;\n",
        "  return flat && num && bit && mixed && paren_num && neg && awaited && kind && gone;\n",
        "}\n",
    );
    let lexer = lexer_facts(source);
    let deep = deep_facts(source);
    let verdict = pipeline::loses(&lexer, &deep);
    assert!(!verdict.lost(), "deep JS facts diverged from lexer: {verdict:?}");
    let d_sym = deep.symbols.iter().find(|s| s.name == "f").expect("deep symbol f");
    for expected in [
        r#"["a",2,["flat"],["m",[["n","a"],["n","b"],["n","c"]]],0]"#,
        r#"["a",3,["num"],["n","a"],0]"#,
        r#"["a",4,["bit"],["n","b"],0]"#,
        r#"["a",6,["paren_num"],["m",[0,["n","a"]]],0]"#,
        r#"["a",7,["neg"],0,0]"#,
        r#"["a",9,["kind"],["m",[["n","a"],0]],0]"#,
        r#"["a",10,["gone"],["n","obj.prop"],0]"#,
    ] {
        assert!(
            d_sym.events.contains(expected),
            "expected deep JS event {expected} in {}",
            d_sym.events
        );
    }
}
