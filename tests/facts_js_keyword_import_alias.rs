//! An import alias spelled like a TypeScript keyword.
//!
//! vite bin/vite.js:3 `import module from 'node:module'` and motion
//! dist/es/index.mjs:71 `import * as namespace from './…/namespace.mjs'`. The
//! grammar gives `module` and `namespace` their own kind, and the CST bound a
//! default import only from the listed keyword kinds and a namespace import
//! only from an `identifier`, so the alias the lexer recorded was missing.
//! exifr's `import global from './global.mjs'` is the same for `global`.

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

#[test]
fn a_keyword_spelled_alias_is_bound() {
    for (source, alias) in [
        ("import module from 'node:module'\nmodule.createRequire(x);\n", "module"),
        ("import * as namespace from './namespace.mjs';\nexport { namespace as Reorder };\n", "namespace"),
        ("import * as ns from './ns.js';\n", "ns"),
        // exifr src/polyfill/ie.mjs:1, `global` being another TypeScript word.
        ("import global from './global.mjs'\nexport var hasMap = global.Map !== undefined;\n", "global"),
    ] {
        let language = langs::by_content("js", source.as_bytes()).expect("a JavaScript row");
        let lexer = parser::parse(source.as_bytes(), language);
        let cst = deep_integration::parse_file(source.as_bytes(), Lang::JavaScript).expect("a JavaScript tree");
        let deep = deep_facts::extract(source.as_bytes(), &cst, Lang::JavaScript);
        assert!(deep.imports.iter().any(|import| import.alias == alias), "{source}: no {alias} import");
        let verdict = pipeline::loses_in(&lexer, &deep, source);
        assert!(!verdict.lost(), "{source}: {}", verdict.detail());
    }
}
