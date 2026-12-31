//! The TypeScript reader's coverage table.
//!
//! The mirror of `tests/js_coverage.rs`: every construct the plan claims the TS
//! reader covers is one row, and one row is one assertion — both readers read
//! the smallest source that exercises the construct and the guard finds nothing
//! to fall back for. The plain JavaScript rows are repeated here so a TS-only
//! change cannot silently break the node set the two grammars share.
//!
//! A construct that does not read cleanly yet is *asserted to fail*, not
//! skipped: `KNOWN_GAPS` names the exact disagreement, so closing one without
//! moving the row up fails the suite.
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
    let language = langs::by_content("ts", source.as_bytes()).expect("a TypeScript row");
    parser::parse(source.as_bytes(), language)
}

fn deep_facts(source: &str) -> Facts {
    let cst = deep_integration::parse_file(source.as_bytes(), Lang::TypeScript).expect("a deep parse");
    deep_facts::extract(source.as_bytes(), &cst, Lang::TypeScript)
}

/// One row per construct that reads cleanly today.
const COVERAGE: &[(&str, &str)] = &[
    (
        "import-equals: a require declaration is an import, not a call",
        "import fs = require('fs');\nimport _ = require(\"../index\");\n",
    ),
    (
        "type annotations: variables, parameters, returns and fields",
        "function f(a: number, b: string): boolean {\n  const c: number = a + 1;\n  return b.length > c;\n}\n",
    ),
    (
        "interface: properties, optional members, methods and extends",
        "interface Base {\n  id: number;\n}\ninterface User extends Base {\n  name: string;\n  nick?: string;\n  greet(who: string): string;\n}\n",
    ),
    (
        "generics on functions, classes and interfaces with a constraint",
        "interface Box<T> {\n  value: T;\n}\nfunction id<T extends object>(x: T): T {\n  return x;\n}\nclass Holder<T> {\n  constructor(private item: T) {}\n}\n",
    ),
    (
        "enums: numeric, string and computed",
        "enum Direction {\n  Up,\n  Down = 4,\n}\nenum Named {\n  A = 'a',\n  B = 'b',\n}\n",
    ),
    (
        "namespaces with exported members",
        "namespace NS {\n  export const x = 1;\n  export function f() {\n    return x;\n  }\n}\n",
    ),
    (
        "import type and export type",
        "import type { Foo } from './foo';\nexport type Bar = Foo | null;\nexport function f(x: Bar) {\n  return x;\n}\n",
    ),
    (
        "abstract classes with implements and access modifiers",
        "abstract class Shape {\n  protected name: string;\n  private size = 0;\n  abstract area(): number;\n  describe(): string {\n    return this.name;\n  }\n}\nclass Square extends Shape implements Shape {\n  area(): number {\n    return 1;\n  }\n}\n",
    ),
    (
        "readonly, definite assignment, getters and setters",
        "class A {\n  readonly id: number = 1;\n  name!: string;\n  get label(): string {\n    return this.name;\n  }\n  set label(v: string) {\n    this.name = v;\n  }\n}\n",
    ),
    (
        "satisfies and as clauses",
        "const cfg = { a: 1 } satisfies Record<string, number>;\nconst n = (cfg as unknown as { a: number }).a;\n",
    ),
    (
        "type aliases: unions, intersections, function and tuple types",
        "type Id = string | number;\ntype Pair = { a: number } & { b: number };\ntype Fn = (x: number) => void;\ntype Tup = [number, string];\n",
    ),
    (
        "type operators: keyof, typeof, indexed access and non-null",
        "type K = keyof { a: number };\ntype T = typeof globalThis;\ntype V = { a: number }['a'];\nfunction f(x?: string) {\n  return x!.length;\n}\n",
    ),
    (
        "JS node set: statements, arrows, destructuring and templates",
        "function f({ a, b }: { a: number; b: number }, [c]: number[]) {\n  const double = (x: number) => x * 2;\n  const s = tag`v ${a} ${b} ${c}`;\n  return double(a) + s.length;\n}\n",
    ),
    (
        "JS node set: classes, optional chaining and exports",
        "export default class A extends B {\n  #secret = 1;\n  static count = 0;\n  get value(): number {\n    return this.#secret;\n  }\n  call(x?: { d(): number }) {\n    return x?.d() ?? 0;\n  }\n}\n",
    ),
    (
        "decorators on a class, a method and a property",
        "function dec(...args: unknown[]) {\n  return args;\n}\n@dec\nclass A {\n  @dec\n  field: number = 1;\n  @dec\n  method() {\n    return this.field;\n  }\n}\n",
    ),
    (
        "conditional type on a declaration, object type opened on the next line",
        "declare var M: typeof globalThis extends\n    { onmessage: any; M: infer T } ? T : typeof undici.M;\n",
    ),
    (
        "conditional type on a declaration with comma-separated object type and object fallback",
        "var Event: typeof globalThis extends { onmessage: any, Event: infer T }\n    ? T\n    : { prototype: __Event };\n",
    ),
    (
        "a type-parameter list that wraps: an object type inside the list is not the body",
        "export interface encodeKeys<\n  S extends Top & { readonly fields: Struct.Fields },\n  M extends { readonly [K in keyof S[\"fields\"]]?: PropertyKey }\n> extends\n  decodeTo<\n    S\n  >\n{\n  readonly a: number\n}\n",
    ),
    (
        "a heritage clause that wraps: the interface header spans the line break",
        "export interface declareConstructor<T, E> extends\n  Bottom<\n    T,\n    E\n  >\n{\n  readonly id: number\n}\n",
    ),
    (
        "a type operator in front of a group: an extends constraint is not a call",
        "declare const M: <Self extends (new (...args: any[]) => any) & { readonly identifier: string }>(self: Self) => void;\n",
    ),
    (
        "type operators in front of a group: a readonly array constraint is not a call",
        "declare const M: <const Keys extends readonly (\"json\" | \"insert\")[]>(keys: Keys) => void;\n",
    ),
    (
        "type annotations: a generic annotation is cut at its colon, not its commas",
        "interface Matcher<A, B> { id: A; other: B }\nconst proto: Omit<\n  Matcher<any, any, any, any, any>,\n  \"provided\" | \"value\"\n> = {\n  id: 1,\n};\n",
    ),
    (
        "type arguments: `new` with type arguments is one call, not a merge",
        "type Events = \"open\" | \"close\";\ndeclare class Handler<T> {}\nconst handlers = new Map<keyof Events | \"*\", Array<Handler<any>>>();\nconst empty = new Map<string, number>();\n",
    ),
    (
        "an arrow with a function-typed parameter keeps its annotated return type whole",
        "const t = (f: (e: A) => B): C<D, E> => from(f)\nconst u = (f: (e: A) => B): C<D> => from(f)\n",
    ),
    (
        "a generic method signature whose type parameter list wraps in a union",
        "declare abstract class Crypto {\n  getRandomValues<\n    T extends\n      | Int8Array\n      | Uint8Array,\n  >(buffer: T): T;\n}\n",
    ),
];

/// Constructs the reader does not cover yet, with the exact disagreement.
const KNOWN_GAPS: &[(&str, &str, &str)] = &[(
    "a generic call in a multi-line chain: sql<number>`count(*)::int`",
    "const [{ count }] = await db\n    .select({ count: sql<number>`count(*)::int` })\n    .from(UploadEvents);\n",
    "LEX_OVER_EMIT:name: the lexer writes the generic callee and its type argument as names, the CST writes one call",
)];

/// Rows that need the source in hand: the guard excuses them by reading the
/// line the fact sits on, so they can only be compared through `loses_in`.
const LINE_ROWS: &[(&str, &str)] = &[
    (
        "a member signature whose line is opened by another group: has(o: any) in a union type",
        "export declare function f(\n    state: (new (...args: any[]) => unknown) | { has(o: any): boolean },\n    receiver: unknown,\n): boolean;\n",
    ),
    (
        "a generic method signature whose type argument calls import(): setState<K extends keyof import(…).S>",
        "declare class Chart {\n    setState<K extends keyof import(\"./types\").State>(state: import(\"./types\").State, callback?: () => void): void;\n}\n",
    ),
    (
        "an annotated arrow whose annotation is a function type: the name is before the colon",
        "export const getCodePoint: (input: string, index: number) => number = (\n    input: string,\n    index: number,\n): number => input.codePointAt(index)!;\n",
    ),
];

#[test]
fn a_line_that_declares_a_member_is_not_a_call() {
    let mut failed: Vec<String> = Vec::new();
    for (name, source) in LINE_ROWS {
        let verdict = pipeline::loses_in(&lexer_facts(source), &deep_facts(source), source);
        if verdict.lost() {
            failed.push(format!("{name}: {verdict:?}"));
        }
    }
    assert!(failed.is_empty(), "the TS reader falls back on {} row(s):\n{}", failed.len(), failed.join("\n"));
}


#[test]
fn every_claimed_typescript_construct_reads_the_same_on_both_paths() {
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
    assert!(
        failed.is_empty(),
        "the TS reader falls back on {} construct(s):\n{}",
        failed.len(),
        failed.join("\n")
    );
}

#[test]
fn the_known_typescript_gaps_are_still_gaps() {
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
fn generic_decorator_calls_parse_without_errors_or_bogus_symbols() {
    let source = r#"
type EventTypes = 'a' | 'b';
class Handler {
    @EventPattern<EventTypes>('a')
    onEvent() {}
}
"#;
    let cst = deep_integration::parse_file(source.as_bytes(), Lang::TypeScript).expect("deep parse");
    assert_eq!(cst.errors, 0, "generic decorator call should produce 0 CST errors");
    let deep = deep_facts::extract(source.as_bytes(), &cst, Lang::TypeScript);
    assert!(
        !deep.symbols.iter().any(|s| s.name == "EventTypes" && s.owner == "Handler"),
        "generic decorator type argument must not become a bogus member symbol on Handler: {:?}",
        deep.symbols.iter().map(|s| (&s.name, &s.owner, s.kind)).collect::<Vec<_>>()
    );
    let method = deep.symbols.iter().find(|s| s.name == "onEvent").expect("onEvent symbol");
    assert!(
        method.bases.iter().any(|b| b == "EventTypes"),
        "expected EventTypes in onEvent bases, got {:?}",
        method.bases
    );
    let verdict = pipeline::loses_in(&lexer_facts(source), &deep, source);
    assert!(!verdict.lost(), "{}", verdict.detail());
}

#[test]
fn anonymous_class_expression_with_implements_preserves_body_and_bases() {
    let source = r#"
interface ProxyContract {
    exclude(path: string): this;
}
class Builder {
    private static readonly ConfigProxy = class implements ProxyContract {
        private routes: string[] = [];
        exclude(path: string): this {
            this.routes.push(path);
            return this;
        }
    };
}
"#;
    let cst = deep_integration::parse_file(source.as_bytes(), Lang::TypeScript).expect("deep parse");
    assert_eq!(cst.errors, 0, "class implements expression should produce 0 CST errors");
    let deep = deep_facts::extract(source.as_bytes(), &cst, Lang::TypeScript);
    assert!(
        !deep.symbols.iter().any(|s| s.name == "ProxyContract" && s.kind == facts::KIND_FUNCTION),
        "implements target must not become a bogus function symbol"
    );
    let proxy = deep.symbols.iter().find(|s| s.name == "ConfigProxy").expect("ConfigProxy symbol");
    assert!(
        proxy.bases.iter().any(|b| b == "ProxyContract"),
        "expected ProxyContract in ConfigProxy bases, got {:?}",
        proxy.bases
    );
    assert!(
        proxy.end_line > proxy.line,
        "ConfigProxy span should cover its class body, got {}..{}",
        proxy.line,
        proxy.end_line
    );
    assert!(
        deep.symbols.iter().any(|s| s.name == "exclude" && s.owner == "ConfigProxy"),
        "expected exclude method inside ConfigProxy"
    );
    let verdict = pipeline::loses_in(&lexer_facts(source), &deep, source);
    assert!(!verdict.lost(), "{}", verdict.detail());
}

#[test]
fn typeof_this_in_type_query_parses_without_errors() {
    let source = r#"
class Adapter {
    private corsHook?: (req: string) => void;
    makeHandler() {
        return (
            name: string,
            hookFn: NonNullable<typeof this.corsHook>,
        ) => {
            hookFn(name);
        };
    }
}
"#;
    let cst = deep_integration::parse_file(source.as_bytes(), Lang::TypeScript).expect("deep parse");
    assert_eq!(cst.errors, 0, "typeof this.prop in type_query should produce 0 CST errors");
    let deep = deep_facts::extract(source.as_bytes(), &cst, Lang::TypeScript);
    let arrow = deep
        .symbols
        .iter()
        .find(|s| s.name.starts_with("<anonymous>@"))
        .expect("anonymous arrow symbol");
    assert!(
        arrow.bases.iter().any(|b| b == "NonNullable") && arrow.bases.iter().any(|b| b == "corsHook"),
        "expected NonNullable and corsHook in arrow bases, got {:?}",
        arrow.bases
    );
    let verdict = pipeline::loses_in(&lexer_facts(source), &deep, source);
    assert!(!verdict.lost(), "{}", verdict.detail());
}

#[test]
fn ts47_instantiation_expressions_and_comparisons_parse_cleanly() {
    let cases = [
        "expectTypeOf(createWithContext<CustomApplication>).returns.toEqualTypeOf<Promise<CustomApplication>>();\n",
        "foo(bar<T>);\n",
        "foo(bar<T>, 1);\n",
        "const a = makeBox<number>;\n",
        "const b = (makeBox<number>);\n",
        "const c = [makeBox<number>];\n",
        "const d = { f: makeBox<number> };\n",
        "const e = makeBox<number>.length;\n",
        "const f = makeBox<number>?.length;\n",
        "const g = cond ? makeBox<number> : other;\n",
        "const h = Map<K, Set<V>>;\n",
        "const cmp1 = x > .5;\n",
        "const cmp2 = x > y;\n",
        "const cmp3 = x >\n  y;\n",
        "const call1 = fn<T>(x);\n",
        "const call2 = fn<T>`tpl`;\n",
    ];
    for source in cases {
        let cst = deep_integration::parse_file(source.as_bytes(), Lang::TypeScript).expect("deep parse");
        assert_eq!(cst.errors, 0, "expected 0 CST errors for: {source}");
        let deep = deep_facts::extract(source.as_bytes(), &cst, Lang::TypeScript);
        let verdict = pipeline::loses_in(&lexer_facts(source), &deep, source);
        assert!(!verdict.lost(), "fallback on {source}: {}", verdict.detail());
    }
}
