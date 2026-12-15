//! A merge value's names are covered when they sit inside a call.
//!
//! `(defonce ^:private lock (Object.))` is `c(0;[m:[n:private,c(0;[n:Object])]])`
//! to the one-pass reader, and the guard scopes a merge value to the calls
//! inside it: names loose in the merge were not covered even though the merge
//! carried them (1023 rows in the clojure corpus). The `x` event now wraps the
//! same names in a call, as gather_stmt does for the other languages.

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

fn no_loss(source: &str) {
    let language = langs::by_content("clj", source.as_bytes()).expect("a Clojure row");
    let lexer = parser::parse(source.as_bytes(), language);
    let cst = deep_integration::parse_file(source.as_bytes(), Lang::Clojure).expect("a Clojure tree");
    let deep = deep_facts::extract(source.as_bytes(), &cst, Lang::Clojure);
    let verdict = pipeline::loses_in(&lexer, &deep, source);
    assert!(!verdict.lost(), "{source}\n{}", verdict.detail());
}

#[test]
fn a_def_once_field_keeps_its_names_inside_a_call() {
    // Before the fix the guard fell back on this file at lines 1 and 5.
    no_loss("(ns demo.server\n  (:require [clojure.java.io :as io])\n  (:import [java.net ServerSocket]))\n\n(defonce ^:private lock (Object.))\n\n(defn accept-one [socket handler]\n  (let [client (.accept socket)]\n    (try\n      (handler client)\n      (finally\n        (.close client)))))\n\n(defn serve [port handler]\n  (let [socket (ServerSocket. port)]\n    (accept-one socket handler)))\n\n(defn run [args]\n  (serve 8080 println))\n");
}
