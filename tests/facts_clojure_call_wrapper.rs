//! A merge value's names are covered when they sit inside a call.
//!
//! `(defonce ^:private lock (Object.))` is `c(0;[m:[n:private,c(0;[n:Object])]])`
//! to the one-pass reader, and the guard scopes a merge value to the calls
//! inside it: names loose in the merge were not covered even though the merge
//! carried them (1023 rows in the clojure corpus). The `x` event now wraps the
//! same names in a call, as gather_stmt does for the other languages.

#![cfg(all(feature = "deep", feature = "parser"))]

use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT_DIR: AtomicUsize = AtomicUsize::new(0);

#[track_caller]
fn no_loss(source: &str) {
    let id = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("rg-clojure-wrap-{}-{id}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a temporary directory");
    std::fs::write(dir.join("sample.clj"), source).expect("the sample is written");
    let out = Command::new(env!("CARGO_BIN_EXE_rust-graph"))
        .args(["build", dir.to_str().expect("a UTF-8 path"), "--no-cache", "--stdout"])
        .env("RG_AUDIT", "1")
        .env("RG_LOSSES", "1")
        .output()
        .expect("the binary runs");
    let _ = std::fs::remove_dir_all(&dir);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{source}\n{stderr}");
    let stdout = String::from_utf8(out.stdout).expect("UTF-8 output");
    assert!(
        stdout.contains(r#""deep":1"#)
            && stdout.contains(r#""fallbacks":0"#)
            && !stderr.contains("loss\t"),
        "{source}\n{stderr}"
    );
}

#[test]
fn a_def_once_field_keeps_its_names_inside_a_call() {
    // Before the fix the guard fell back on this file at lines 1 and 5.
    no_loss("(ns demo.server\n  (:require [clojure.java.io :as io])\n  (:import [java.net ServerSocket]))\n\n(defonce ^:private lock (Object.))\n\n(defn accept-one [socket handler]\n  (let [client (.accept socket)]\n    (try\n      (handler client)\n      (finally\n        (.close client)))))\n\n(defn serve [port handler]\n  (let [socket (ServerSocket. port)]\n    (accept-one socket handler)))\n\n(defn run [args]\n  (serve 8080 println))\n");
}

#[test]
fn qualified_and_punctuated_keywords_keep_their_segments() {
    no_loss("(ns demo.kw)\n\n(def cfg\n  {:metadata {:doc/format :markdown}})\n\n(s/def ::defn-args\n  (s/cat :fn-tail (s/alt :arity-1 ::params+body\n                         :arity-n (s/cat :bodies (s/+ (s/spec ::params+body))))))\n");
}

#[test]
fn return_position_call_inside_defn_is_wrapped() {
    no_loss("(ns demo.resp)\n\n(defn charset\n  \"Returns an updated response.\"\n  {:added \"1.1\"}\n  [resp charset]\n  (update-header resp \"Content-Type\"\n                 (fn [content-type]\n                   (-> (or content-type \"text/plain\")\n                       (str/replace #\";\\s*charset=[^;]*\" \"\")\n                       (str \"; charset=\" charset)))))\n");
}

#[test]
fn large_top_level_form_scales_call_and_constant_caps() {
    let mut body = String::from("(ns demo.big)\n\n(deftype BigVec [meta cnt]\n  Object\n");
    for i in 1..=50 {
        body.push_str(&format!("  (m{i} [this x] (f{i} (g{i} x {i})))\n"));
    }
    body.push_str(")\n");
    no_loss(&body);
}

#[test]
fn char_literals_do_not_desync_strings_or_comments() {
    no_loss("(ns demo.charlit)\n\n(def escape-xml-map\n  (zipmap \"'<>\\\"&\" (map #(str \\& % \\;) '[apos lt gt quot amp])))\n\n(defn quote-str [w s]\n  (.append w \\\")\n  (.write w s)\n  (.append w \\\"))\n");
}

#[test]
fn apostrophe_symbols_and_syntax_quoted_defs_parse_without_cst_errors() {
    let source = "(ns demo.syntax\n  (:require [clojure.string :as str]))\n\n(defn step [in']\n  (let [name' (str in')]\n    (if (nil? in')\n      nil\n      [name' in'])))\n\n(defmacro defroutes [name & routes]\n  `(def ~name (list ~@routes)))\n\n(defmacro def-gen [gname]\n  `(do\n     (defn ~(symbol (str \"make-\" gname)) [x]\n       x)\n     (def ^{:private true} ~'table {:a 1})))\n";
    no_loss(source);

    let id = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("rg-clojure-cst-{}-{id}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a temporary directory");
    std::fs::write(dir.join("syntax.clj"), source).expect("the sample is written");
    let out = Command::new(env!("CARGO_BIN_EXE_rust-graph"))
        .args(["build", "--compare", dir.to_str().expect("a UTF-8 path"), "--no-cache", "--stdout"])
        .output()
        .expect("build --compare runs");
    let _ = std::fs::remove_dir_all(&dir);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stderr}");
    assert!(
        !stderr.contains("cst errors"),
        "expected zero CST errors for apostrophe symbols and syntax-quoted defs:\n{stderr}"
    );
}

#[test]
fn defmacro_metadata_is_skipped_and_calls_are_deduplicated() {
    let source = "(ns demo.meta)\n\n(defmacro ^:no-doc let-request [[bindings request] & body]\n  `(let [~bindings ~request]\n     (do ~@body)))\n\n(defmacro ^{:private true :doc \"hi\"} hidden-macro [x]\n  `(inc ~x))\n\n(defn ^:private ^String format-name [x]\n  (str x))\n";
    no_loss(source);

    let id = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("rg-clojure-meta-{}-{id}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a temporary directory");
    let file = dir.join("meta.clj");
    std::fs::write(&file, source).expect("the sample is written");
    let out = Command::new(env!("CARGO_BIN_EXE_rust-graph"))
        .args(["parse-file", file.to_str().expect("a UTF-8 path")])
        .output()
        .expect("parse-file runs");
    let _ = std::fs::remove_dir_all(&dir);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let stdout = String::from_utf8(out.stdout).expect("UTF-8 output");
    assert!(stdout.contains(r#""name":"let-request""#), "missing let-request:\n{stdout}");
    assert!(stdout.contains(r#""name":"hidden-macro""#), "missing hidden-macro:\n{stdout}");
    assert!(stdout.contains(r#""name":"format-name""#), "missing format-name:\n{stdout}");
    assert!(!stdout.contains(r#""name":":no-doc""#), "spurious :no-doc symbol:\n{stdout}");
    assert!(!stdout.contains(r#""name":":private""#), "spurious :private symbol:\n{stdout}");
}

#[test]
fn clojure_namespaces_imports_and_qualified_calls_resolve() {
    let id = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("rg-clojure-resolve-{}-{id}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let files: &[(&str, &str)] = &[
        ("src/clojure/core.clj", "(ns clojure.core)\n(defn inc [x] (+ x 1))\n(defn mapv [f xs] xs)\n"),
        ("src/cljs/core.cljs", "(ns cljs.core)\n(defn inc [x] (+ x 1))\n"),
        ("src/clojure/string.clj", "(ns clojure.string)\n(defn join [sep xs] sep)\n"),
        ("src/clojure/string.cljs", "(ns clojure.string)\n(defn join [sep xs] sep)\n"),
        ("src/cljs/source_map.cljs", "(ns cljs.source-map)\n(defn decode [m] m)\n"),
        ("src/app/alpha.clj", "(ns app.alpha)\n(defn compute [x] x)\n"),
        ("src/app/beta.clj", "(ns app.beta)\n(defn pick [x] x)\n(defn extra [x] x)\n"),
        ("src/app/macros.clj", "(ns app.macros)\n(defmacro with-guard [x] x)\n"),
        ("src/app/macros.cljs", "(ns app.macros)\n(defn runtime-fn [x] x)\n"),
        (
            "src/app/main.clj",
            "(ns app.main\n  (:refer-clojure :exclude [inc])\n  (:require [clojure.string :as str]\n            [app [alpha :as a] [beta :refer [pick] :rename {extra renamed-extra}]]))\n\n(defn run [xs]\n  (str/join \",\" xs)\n  (a/compute xs)\n  (pick xs)\n  (renamed-extra xs)\n  (app.beta/extra xs)\n  (mapv str xs)\n  (inc xs))\n",
        ),
        (
            "src/app/client.cljs",
            "(ns app.client\n  (:require [clojure.string :as str]\n            [cljs.source-map :as sm]\n            [app.macros :as m]))\n\n(defn render [xs]\n  (str/join \"-\" xs)\n  (sm/decode xs)\n  (m/runtime-fn xs)\n  (m/with-guard xs)\n  (inc xs))\n",
        ),
    ];
    for (rel, body) in files {
        let path = dir.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).expect("create parent dir");
        std::fs::write(&path, body).expect("write fixture");
    }
    let out = Command::new(env!("CARGO_BIN_EXE_rust-graph"))
        .args(["build", dir.to_str().expect("UTF-8 path"), "--no-cache", "--stdout"])
        .env("RG_AUDIT", "1")
        .env("RG_LOSSES", "1")
        .output()
        .expect("build runs");
    let _ = std::fs::remove_dir_all(&dir);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stderr}");
    assert!(!stderr.contains("loss\t"), "unexpected loss:\n{stderr}");
    let stdout = String::from_utf8(out.stdout).expect("UTF-8 output");
    assert!(stdout.contains(r#""fallbacks":0"#), "unexpected fallback:\n{stdout}");

    for expected in [
        // Paired .clj/.cljs extension disambiguation
        r#""file":"src/app/main.clj","line":3,"module":"clojure.string","name":"","alias":"str","star":false,"target":"src/clojure/string.clj""#,
        r#""file":"src/app/client.cljs","line":2,"module":"clojure.string","name":"","alias":"str","star":false,"target":"src/clojure/string.cljs""#,
        // Hyphen-to-underscore namespace mapping
        r#""file":"src/app/client.cljs","line":3,"module":"cljs.source-map","name":"","alias":"sm","star":false,"target":"src/cljs/source_map.cljs""#,
        // Prefix-list require + :as + :refer + :rename
        r#""file":"src/app/main.clj","line":4,"module":"app.alpha","name":"","alias":"a","star":false,"target":"src/app/alpha.clj""#,
        r#""file":"src/app/main.clj","line":4,"module":"app.beta","name":"pick","alias":"pick","star":false,"target":"src/app/beta.clj""#,
        r#""file":"src/app/main.clj","line":4,"module":"app.beta","name":"extra","alias":"renamed-extra","star":false,"target":"src/app/beta.clj""#,
        // Qualified alias/fn, :refer, :rename, full-ns/fn, and implicit core edges
        r#""caller":"src/app/main.clj:run","callee":"src/clojure/string.clj:join","line":7,"kind":"call","tag":"EXTRACTED","strategy":"import""#,
        r#""caller":"src/app/main.clj:run","callee":"src/app/alpha.clj:compute","line":8,"kind":"call","tag":"EXTRACTED","strategy":"import""#,
        r#""caller":"src/app/main.clj:run","callee":"src/app/beta.clj:pick","line":9,"kind":"call","tag":"EXTRACTED","strategy":"import""#,
        r#""caller":"src/app/main.clj:run","callee":"src/app/beta.clj:extra","line":10,"kind":"call","tag":"EXTRACTED","strategy":"import""#,
        r#""caller":"src/app/main.clj:run","callee":"src/app/beta.clj:extra","line":11,"kind":"call","tag":"EXTRACTED","strategy":"import""#,
        r#""caller":"src/app/main.clj:run","callee":"src/clojure/core.clj:mapv","line":12,"kind":"call","tag":"EXTRACTED","strategy":"star-import""#,
        // CLJS calls: .cljs string, hyphenated source-map, companion .clj macro, and implicit cljs.core
        r#""caller":"src/app/client.cljs:render","callee":"src/clojure/string.cljs:join","line":7,"kind":"call","tag":"EXTRACTED","strategy":"import""#,
        r#""caller":"src/app/client.cljs:render","callee":"src/cljs/source_map.cljs:decode","line":8,"kind":"call","tag":"EXTRACTED","strategy":"import""#,
        r#""caller":"src/app/client.cljs:render","callee":"src/app/macros.cljs:runtime-fn","line":9,"kind":"call","tag":"EXTRACTED","strategy":"import""#,
        r#""caller":"src/app/client.cljs:render","callee":"src/app/macros.clj:with-guard","line":10,"kind":"call","tag":"EXTRACTED","strategy":"import""#,
        r#""caller":"src/app/client.cljs:render","callee":"src/cljs/core.cljs:inc","line":11,"kind":"call","tag":"EXTRACTED","strategy":"star-import""#,
    ] {
        assert!(stdout.contains(expected), "missing expected edge/import:\n{expected}\n\nin:\n{stdout}");
    }
    // `:refer-clojure :exclude [inc]` prevents implicit clojure.core:inc edge in main.clj
    assert!(
        !stdout.contains(r#""caller":"src/app/main.clj:run","callee":"src/clojure/core.clj:inc""#),
        "excluded core symbol inc should not resolve to clojure.core:inc:\n{stdout}"
    );
}
