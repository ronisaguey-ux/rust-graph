//! R facts: what an expression writes, from the lexer and, in a build that has
//! it, from the CST. Both readers write one record.

use std::process::Command;

/// The symbols, imports, edges and flows of `body`, one build per reader.
fn record(file: &str, body: &str) -> String {
    let mut records = Vec::new();
    for reader in ["--lexer", "--deep"] {
        if reader == "--deep" && !cfg!(all(feature = "deep", feature = "parser")) {
            continue;
        }
        let dir = std::env::temp_dir().join(format!("rg-r-{}-{file}{reader}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("a temporary directory");
        std::fs::write(dir.join(file), body).expect("the sample is written");
        let out = Command::new(env!("CARGO_BIN_EXE_rust-graph"))
            .args(["build", dir.to_str().expect("a UTF-8 path"), "--no-cache", reader, "--stdout"])
            .output()
            .expect("the binary runs");
        std::fs::remove_dir_all(&dir).expect("the directory is removed");
        let graph = String::from_utf8(out.stdout).expect("UTF-8 output");
        let rows = ["\"id\":", "\"module\":", "\"caller\":", "\"events\":"];
        let kept: Vec<&str> = graph.lines().filter(|line| rows.iter().any(|row| line.contains(row))).collect();
        records.push(kept.join("\n"));
    }
    assert!(records.windows(2).all(|pair| pair[0] == pair[1]), "the readers differ:\n{}", records.join("\n\n"));
    records.swap_remove(0)
}

#[track_caller]
fn holds(record: &str, facts: &[&str]) {
    for fact in facts {
        assert!(record.contains(fact), "no {fact} in:\n{record}");
    }
}

#[test]
fn a_newline_ends_a_statement_only_outside_parentheses() {
    let body = "\
x <- f(a
  , b)
y <- a +
  b
if (x) {
  g(1)
}
# the arm below belongs to the `if` above
else h(2)
(z)
";
    holds(&record("newline.R", body), &[
        r#"["a",1,["x"],["c",0,0,[["n","a"],["n","b"]]],0],["a",3,["y"],["m",[["n","a"],["n","b"]]],0]"#,
        r#"["x",5,["n","x"]],["b"],["x",6,["c",1,0,[0]]],["e"],["f"],["x",9,["c",2,0,[0]]],["j"],["x",10,["n","z"]]"#,
    ]);
}

#[test]
fn keyword_newlines_still_open_the_parenthesis() {
    let body = "\
f <- function
(x, y = 1) x + y
g <- \\
(x) x
h <- if
(a) b else c
k <- for
(i in xs) i
j <- while
(a) b
for
(i in xs) print(i)
if
(a) b else c
while
(a) b
";
    let rec = record("keywords.R", body);
    holds(&rec, &[
        r#""name":"f","owner":"","file":"keywords.R","line":1,"end_line":2,"kind":"function","lang":"R","params":["x","y"]"#,
        r#""name":"g","owner":"","file":"keywords.R","line":3,"end_line":4,"kind":"function","lang":"R","params":["x"]"#,
        r#"["x",2,["m",[["n","x"],["n","y"]]]]"#,
        r#"["a",5,["h"],["m",[["n","b"],["n","c"]]],0]"#,
        r#"["a",7,["k"],0,0]"#,
        r#"["a",9,["j"],0,0]"#,
        r#"["a",11,["i"],["n","xs"],0]"#,
        r#""calls":[["print",12,null,null,0]]"#,
        r#"["x",16,["n","a"]],["b"],["x",16,["n","b"]]"#,
    ]);
}

#[test]
fn a_function_is_named_by_what_it_is_assigned_to() {
    let body = "\
area <- function(w, h = side(w), ...) w * h
obj$grow = function(n) {
  return(n)
}
sq <- \\(k) k^2
`%+%` <- function(a, b) paste0(a, b)
lapply(xs, function(i, n = m(i)) {
  p(i)
})
sapply(xs, function(i, n = m(i)) q(i))
";
    holds(&record("names.R", body), &[
        r#""name":"area","owner":"","file":"names.R","line":1,"end_line":1,"kind":"function","lang":"R","params":["w","h","..."]"#,
        r#""name":"grow","owner":"","file":"names.R","line":2,"end_line":4"#,
        r#""name":"sq","owner":"","file":"names.R","line":5"#,
        r#""name":"%+%","owner":"","file":"names.R","line":6"#,
        r#"names.R:<anonymous>@7","name":"<anonymous>@7""#,
        r#""events":[["a",1,["h"],["c",0,0,[["n","w"]]],1],["x",1,["m",[["n","w"],["n","h"]]]]]"#,
        r#"["r",3,["n","n"]]"#,
        r#"["c",1,0,[["n","xs"],["m",[["c",2,0,[["n","i"]]],["c",3,0,[["n","i"]]]]]]]"#,
    ]);
}

#[test]
fn an_assignment_stores_into_the_name_under_it() {
    let body = "\
names(x)[2] <- v
x$b$c <<- 1
x[f(i)] = 2
g(1) -> w
a <- b <- 3
r <- Repo$new(1)
";
    holds(&record("assign.R", body), &[
        r#"["a",1,["x"],["c",0,0,[["n","x"],["n","v"]]],1],["a",2,["x.b.c"],0,0]"#,
        r#"["x",3,["c",1,0,[["n","i"]]]],["a",3,["x"],0,1],["a",4,["w"],["c",2,0,[0]],0]"#,
        r#"["a",5,["b"],0,0],["a",5,["a"],["n","b"],0],["a",6,["r"],["c",3,["n","Repo"],[0]],0]"#,
        r#"["names<-",1,"#,
    ]);
}

#[test]
fn control_flow_is_a_value() {
    let body = "\
z <- if (a) {
  t <- p(1)
  t
} else if (b) q(2) else 0
for (i in xs) next
repeat {
  k(i)
}
";
    holds(&record("value.R", body), &[
        r#"["x",1,["n","a"]],["b"],["a",2,["t"],["c",0,0,[0]],0],["e"],["x",4,["n","b"]],["e"],["f"],["j"]"#,
        r#"["a",1,["z"],["m",[["n","t"],["c",1,0,[0]]]],0],["b"],["a",5,["i"],["n","xs"],0],["j"],["b"],["x",7,["#,
    ]);
}

#[test]
fn a_pipe_passes_its_left_side() {
    let body = "\
x |> f(1) |> g(y = _)
x %>% pkg::h(2, .) %>% k
";
    holds(&record("pipe.R", body), &[
        r#"["x",1,["c",1,0,[["k","y",["c",0,0,[["n","x"],0]]]]]]"#,
        r#"["x",2,["c",3,0,[["c",2,["n","pkg"],[0,["n","x"]]]]]]"#,
    ]);
}

#[test]
fn a_package_is_imported_unless_its_name_is_computed() {
    let body = "\
library(dplyr)
suppressMessages(require(\"tidyr\"))
source('util.R')
library(p, character.only = TRUE)
";
    let record = record("attach.R", body);
    holds(&record, &[
        r#""line":1,"module":"dplyr","name":"","alias":"dplyr","star":true"#,
        r#""line":2,"module":"tidyr""#,
        r#""line":3,"module":"util.R""#,
        r#"["library",4,"#,
    ]);
    assert!(!record.contains(r#""module":"p""#), "{record}");
}

#[test]
fn a_dot_is_a_letter_of_a_name() {
    let body = "\
.half <- function(x) x / 2
is.whole <- function(x) x == round(x)
both <- function(x) {
  is.whole(.half(x))
}
other <- function(x) f(x)$half()
";
    let record = record("dots.R", body);
    holds(&record, &[
        r#"{"caller":"dots.R:both","callee":"dots.R:.half","line":4"#,
        r#"{"caller":"dots.R:both","callee":"dots.R:is.whole","line":4"#,
        r#"[".half",6,null"#,
    ]);
}

#[test]
fn text_is_not_code() {
    let body = "\
a <- r\"(\\\" not(1) )\"
b <- 'two
  lines(2)'
`odd name`(3) # g(4)
";
    let record = record("text.R", body);
    holds(&record, &[r#"["a",1,["a"],0,0],["a",2,["b"],0,0]"#, r#""calls":[["odd name",4,null,null,0]]"#]);
}

#[test]
fn a_notebook_is_read_in_its_chunks() {
    let body = "\
---
title: It's
---
Call f(1) (or don't
```{r setup, echo=FALSE}
g(2)
```
and h(3
";
    let record = record("note.Rmd", body);
    holds(&record, &[r#""calls":[["g",6,null,null,0]]"#]);
}

#[test]
fn r6_and_s4_classes_and_methods_are_named() {
    let body = "\
DataMask <- R6::R6Class(
  \"DataMask\",
  inherit = BaseMask,
  public = list(
    initialize = function(data, by) {
      self$data <- data
    },
    eval_all = function(quo) eval(quo)
  ),
  private = list(
    reset = function() {
      NULL
    }
  )
)
setClass(\"ExpClass\", slots = c(x = \"numeric\"), contains = c(\"BaseA\", \"BaseB\"))
setClassUnion(\"NumOrChar\", members = c(\"numeric\", \"character\"))
setRefClass(\"RefBox\", contains = \"BaseRef\", methods = list(
  peek = function() {
    .self$val
  }
))
setGeneric(\"describe\", function(x, ...) standardGeneric(\"describe\"))
setMethod(\"describe\", \"ExpClass\", function(x) {
  print(x@x)
})
setReplaceMethod(\"label\", \"ExpClass\", function(x, value) {
  x@label <- value
  x
})
assign(\"helper_fn\", function(a) a + 1)
";
    let rec = record("classes.R", body);
    holds(&rec, &[
        r#""name":"DataMask","owner":"","file":"classes.R","line":1,"end_line":13,"kind":"class","lang":"R","params":[],"bases":["BaseMask"]"#,
        r#""name":"initialize","owner":"DataMask","file":"classes.R","line":5,"end_line":7,"kind":"function","lang":"R","params":["data","by"]"#,
        r#""name":"eval_all","owner":"DataMask","file":"classes.R","line":8,"end_line":8,"kind":"function","lang":"R","params":["quo"]"#,
        r#""name":"reset","owner":"DataMask","file":"classes.R","line":11,"end_line":13,"kind":"function","lang":"R","params":[]"#,
        r#""name":"ExpClass","owner":"","file":"classes.R","line":16,"end_line":16,"kind":"class","lang":"R","params":[],"bases":["BaseA","BaseB"]"#,
        r#""name":"NumOrChar","owner":"","file":"classes.R","line":17,"end_line":17,"kind":"class","lang":"R","params":[],"bases":["numeric","character"]"#,
        r#""name":"RefBox","owner":"","file":"classes.R","line":18,"end_line":21,"kind":"class","lang":"R","params":[],"bases":["BaseRef"]"#,
        r#""name":"peek","owner":"RefBox","file":"classes.R","line":19,"end_line":21,"kind":"function","lang":"R","params":[]"#,
        r#""name":"describe","owner":"","file":"classes.R","line":23,"end_line":23,"kind":"function","lang":"R","params":["x","..."]"#,
        r#""name":"describe","owner":"ExpClass","file":"classes.R","line":24,"end_line":26,"kind":"function","lang":"R","params":["x"]"#,
        r#""name":"label<-","owner":"ExpClass","file":"classes.R","line":27,"end_line":30,"kind":"function","lang":"R","params":["x","value"]"#,
        r#""name":"helper_fn","owner":"","file":"classes.R","line":31,"end_line":31,"kind":"function","lang":"R","params":["a"]"#,
    ]);
    assert!(!rec.contains("<anonymous>@"), "unexpected anonymous symbol in:\n{rec}");
}

#[test]
fn namespace_and_sys_source_imports_are_recorded() {
    let body = "\
if (requireNamespace(\"dbplyr\", quietly = TRUE)) {
  loadNamespace(\"rlang\")
}
base::attachNamespace(\"methods\")
sys.source(\"helpers.R\", envir = env)
requireNamespace(dynamic_pkg)
";
    let rec = record("ns_imports.R", body);
    holds(&rec, &[
        r#""line":1,"module":"dbplyr","name":"","alias":"dbplyr","star":true"#,
        r#""line":2,"module":"rlang""#,
        r#""line":4,"module":"methods""#,
        r#""line":5,"module":"helpers.R""#,
        r#"["requireNamespace",6,"#,
    ]);
    assert!(!rec.contains(r#""module":"dynamic_pkg""#), "{rec}");
}

#[test]
fn s4_group_generics_and_old_classes_are_named() {
    let body = "\
setGroupGeneric(where = env, \"Math\", function(x) NULL)
methods::setGroupGeneric(\"Ops\", def = function(e1, e2) standardGeneric(\"Ops\"))
setOldClass(\"ts\", S4Class = \"ts\", where = env)
methods::setOldClass(c(\"ordered\", \"factor\"))
";
    let rec = record("s4_extra.R", body);
    holds(&rec, &[
        r#""name":"Math","owner":"","file":"s4_extra.R","line":1,"end_line":1,"kind":"function","lang":"R","params":["x"]"#,
        r#""name":"Ops","owner":"","file":"s4_extra.R","line":2,"end_line":2,"kind":"function","lang":"R","params":["e1","e2"]"#,
        r#""name":"ts","owner":"","file":"s4_extra.R","line":3,"end_line":3,"kind":"class","lang":"R","params":[]"#,
        r#""name":"ordered","owner":"","file":"s4_extra.R","line":4,"end_line":4,"kind":"class","lang":"R","params":[],"bases":["factor"]"#,
    ]);
    assert!(!rec.contains("<anonymous>@"), "unexpected anonymous symbol in:\n{rec}");
}

#[test]
fn empty_and_sparse_argument_lists_match_across_readers() {
    let body = "\
f()
x[, 1]
x[1, ]
x[,,]
g(a = , b = y)
";
    let rec = record("sparse_args.R", body);
    holds(&rec, &[
        r#"["c",0,0,[]]"#,
        r#"["c",1,0,[["k","a",0],["k","b",["n","y"]]]]"#,
    ]);
}
