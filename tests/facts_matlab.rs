//! MATLAB and Octave facts: what the line reader and the CST write for the same
//! source, and that the audit finds nothing the CST lost.
//!
//! Run with `cargo test --features "deep parser" --test facts_matlab`.
#![cfg(all(feature = "deep", feature = "parser"))]

use std::process::Command;

/// The rows of the graph of `files`, read by `reader`. The default reader
/// compares both and falls back to the lines if the tree lost a fact.
fn build(name: &str, files: &[(&str, &str)], reader: Option<&str>) -> String {
    let folder = format!("rg-matlab-{}-{name}{}", std::process::id(), reader.unwrap_or("--both"));
    let dir = std::env::temp_dir().join(folder);
    std::fs::create_dir_all(&dir).expect("a temporary directory");
    for (file, body) in files {
        let path = dir.join(file);
        std::fs::create_dir_all(path.parent().expect("a parent")).expect("a directory");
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
    all(name, &[("a.m", body)], facts, absent);
}

#[test]
fn a_quote_after_a_value_is_an_operator() {
    let body = r##"function [q, r] = f (a, b)
  x = a'; y = [a' b'; g(a)' 'it''s'];
  z = a.b' * "k(1)" + h ({1, 'm(2)'}{1});
  w = [a -b, c - d, e(1) (2)];  % n(3)
  %{
  o (4)
  %}
  q = x.^2'; r = !y;
end
"##;
    let facts = [
        r#"["a",2,["x"],["n","a"],0]"#,
        r#"["g",2,null,null,0]"#,
        r#"["h",3,null,null,0]"#,
        r#"["r",9,["m",[["n","q"],["n","r"]]]]"#,
        r#""name":"f","owner":"","file":"a.m","line":1,"end_line":9"#,
        r#""params":["a","b"]"#,
    ];
    both("quotes", body, &facts, &[r#"["k",3"#, r#"["m",3"#, r#"["n",4"#, r#"["o",6"#]);
}

#[test]
fn a_bracket_after_a_variable_picks_an_element() {
    let body = r##"function r = pick (list, at = first (1))
  item = list(at);
  item(end+1) = grow (item);
  r = (item > 1)(:);
  s.data = 1;
  s.data(2) = s.data(size (r));
  c = {1}; c{2}(3).name = r;
  c{find (r, 1)} = {none (1)};
  show (item, "LineWidth", 2, color = pick (r));
end
"##;
    let facts = [
        r#"["a",1,["at"],["c",0,0,[0]],1]"#,
        r#"["a",2,["item"],["n","list"],0]"#,
        r#"["grow",3,null,null,0]"#,
        r#"["size",6,null,null,0]"#,
        r#"["find",8,null,null,0]"#,
        r#"["show",9,null,null,0]"#,
        r#"["k","color","#,
        r#"["pick",9,"a.m:pick",null,0]"#,
    ];
    both("elements", body, &facts, &[r#"["list",3"#, r#"["item",4"#, r#"["s.data","#, r#"["none","#]);
}

#[test]
fn every_block_ends_where_it_says() {
    let body = r##"function f (a)
  if a, g1 (a); elseif g2 (a) g3; else, g4 (), endif
  for i = 1:n1 (a) k1 (i); endfor
  while true, k2 (); break; endwhile
  do i++; until k3 (i)
  switch (k4 (a))
    case {1, 'x'}
      k5 ();
    otherwise
      k6 ();
  endswitch
  try, k7 (); catch err, k8 (err); end_try_catch
  unwind_protect
    k9 ();
  unwind_protect_cleanup
    hold on
  end_unwind_protect
  return
endfunction
f (1);
"##;
    let names = ["g1", "g2", "g3", "g4", "n1", "k1", "k2", "k3", "k4", "k5", "k6", "k7", "k8", "k9", "hold"];
    let calls: Vec<String> = names.iter().map(|name| format!(r#"["{name}","#)).collect();
    let mut facts: Vec<&str> = calls.iter().map(String::as_str).collect();
    facts.push(r#""name":"f","owner":"","file":"a.m","line":1,"end_line":19"#);
    facts.push(r#"["f",20,"a.m:f",null,0]"#);
    both("blocks", body, &facts, &[r#"["break""#, r#"["on""#, r#"["end"#]);
}

#[test]
fn functions_without_an_end_follow_each_other() {
    let body = "function a (x)\n  b (x);\n\n% of b\nfunction b (x)\n  if x, c; end\n";
    let facts = [
        r#""name":"a","owner":"","file":"a.m","line":1,"end_line":2"#,
        r#""name":"b","owner":"","file":"a.m","line":5,"end_line":6"#,
        r#"["b",2,"a.m:b",null,0]"#,
        r#"["c",6,null,null,0]"#,
    ];
    both("open", body, &facts, &[]);
}

#[test]
fn a_method_calls_what_its_object_has() {
    let shape = r##"classdef (Sealed) Shape < handle & base.Thing
  properties (Access = private)
    size = zeros (3)
    name
  end
  events
    Changed
  end
  methods
    function obj = Shape (n)
      obj@base.Thing (n);
      obj.size = n;
      obj.grow (2);
    end
    function r = grow (obj, by)
      r = obj.size(1) * by;
      shrink (obj, by);
      obj.shrink;
    end
    function shrink (this, by)
      disp (this.name);
    end
  end
  methods (Static)
    function make (n)
      s = Shape (n);
      s.grow (1);
    end
  end
end
"##;
    let files = [("Shape.m", shape), ("Disc.m", "classdef Disc < Shape\nend\n"), ("run.m", "s = Shape (4);\ns.grow (3);\nd = Disc (1);\nd.grow (2);\n")];
    let facts = [
        r#""name":"Shape","owner":"","file":"Shape.m","line":1,"end_line":30,"kind":"class""#,
        r#""name":"grow","owner":"Shape","file":"Shape.m","line":15,"end_line":19"#,
        r#"["zeros",3,null,null,0]"#,
        r#"["self.grow",13,"Shape.m:Shape.grow",null,0]"#,
        r#"["self.shrink",17,"Shape.m:Shape.shrink",null,0]"#,
        r#"["self.shrink",18,"Shape.m:Shape.shrink",null,0]"#,
        r#"["base.Thing",11,"#,
        r#"["s.grow",27,"Shape.m:Shape.grow",null,0]"#,
        r#"["Shape",1,"Shape.m:Shape",null,1]"#,
        r#"["s.grow",2,"Shape.m:Shape.grow",null,0]"#,
        r#"["d.grow",4,"Shape.m:Shape.grow",null,0]"#,
    ];
    all("class", &files, &facts, &[r#"["self.size","#, r#"["obj."#, r#"["Changed""#]);
}

#[test]
fn a_function_without_a_name_runs_where_it_stands() {
    let body = r##"function r = f (list)
  g = @(x, y) save (x) + y;
  r = cellfun (@(x) keep (x), list, "UniformOutput", false);
  arrayfun (@f, r);
end
"##;
    let facts = [
        r#"["save",2,null,null,0]"#,
        r#"["a",3,["x"],["m",[["n","list"],["n","false"]]],0]"#,
        r#"["keep",3,null,null,0]"#,
        r#"["cellfun",3,null,null,0]"#,
        r#"[["n","f"],["n","r"]]"#,
    ];
    both("closures", body, &facts, &[]);
}

#[test]
fn an_octave_file_is_read_as_one() {
    let body = "## Copyright\n\nfunction y = f (x)\n  y = {x ...\n    + (1)};\n  # not (code)\n  y += g (x) \\ 2;\nendfunction\n\n%!test <*1>\n%! f (1);\n";
    let facts = [r#""lang":"M""#, r#"["g",7,null,null,0]"#, r#""line":3,"end_line":8"#];
    both("octave", body, &facts, &[r#"["not""#, r#"["f",11"#]);
}

#[test]
fn damage_costs_only_what_it_stands_in() {
    let body = "end\nfunction f (a)\n  x = $ g (a) +;\n  k (a));\nend\nfunction h ()\n  m ('a);\n  n ();\nend\n";
    let facts = [
        r#""name":"f","owner":"","file":"a.m","line":2,"end_line":5"#,
        r#"["k",4,null,null,0]"#,
        r#""name":"h","owner":"","file":"a.m","line":6,"end_line":9"#,
        r#"["n",8,null,null,0]"#,
    ];
    for reader in ["--lexer", "--deep"] {
        let graph = build("damage", &[("a.m", body)], Some(reader));
        for fact in facts {
            assert!(graph.contains(fact), "{reader} writes no {fact} in:\n{graph}");
        }
    }
}

#[test]
fn do_and_until_work_as_matlab_identifiers_and_octave_loops() {
    let body = r##"function out = step (dz, dn, dv, do)
  until = norm ([dz; dn; dv; do]);
  do = until + 1;
  out = do;
  i = 0;
  do
    i = i + 1;
  until (i >= out)
end
"##;
    let facts = [
        r#""name":"step","owner":"","file":"a.m","line":1,"end_line":9"#,
        r#""params":["dz","dn","dv","do"]"#,
        r#"["norm",2,null,null,0]"#,
    ];
    both("do_until", body, &facts, &[]);
}

#[test]
fn package_folders_resolve_classes_functions_and_their_methods() {
    let map = r##"classdef Map
  methods (Static)
    function out = keys (m)
      out = m;
    end
  end
  methods
    function out = values (self)
      out = self;
    end
  end
end
"##;
    let names = "function out = makeUniqueStrings (in)\n  out = in;\nend\n";
    let base = r##"classdef Base
  methods
    function r = grow (self, by)
      r = by;
    end
  end
end
"##;
    let child = r##"classdef Child < shapes.Base
  methods
    function r = step (self, by)
      r = self.grow (by);
    end
  end
end
"##;
    let run = r##"function use (x)
  m = containers.Map ();
  k = containers.Map.keys (m);
  v = m.values ();
  s = matlab.lang.makeUniqueStrings (x);
end
"##;
    let files = [
        ("+containers/Map.m", map),
        ("+matlab/+lang/makeUniqueStrings.m", names),
        ("+shapes/Base.m", base),
        ("Child.m", child),
        ("run.m", run),
    ];
    let facts = [
        r#"{"caller":"run.m:use","callee":"+containers/Map.m:Map","line":2,"kind":"call","tag":"INFERRED","strategy":"package"}"#,
        r#"{"caller":"run.m:use","callee":"+containers/Map.m:Map.keys","line":3,"kind":"call","tag":"INFERRED","strategy":"package"}"#,
        r#"{"caller":"run.m:use","callee":"+containers/Map.m:Map.values","line":4,"kind":"call","tag":"INFERRED","strategy":"typed-variable"}"#,
        r#"{"caller":"run.m:use","callee":"+matlab/+lang/makeUniqueStrings.m:makeUniqueStrings","line":5,"kind":"call","tag":"INFERRED","strategy":"package"}"#,
        r#""caller":"Child.m:Child.step","callee":"+shapes/Base.m:Base.grow""#,
    ];
    all("package", &files, &facts, &[]);
}

#[test]
fn class_folders_and_private_helpers_resolve_methods_and_calls() {
    let widget = r##"classdef Widget
  methods
    function r = run (obj, x)
      r = obj.ext_method (x);
      r = nested (r);
      function y = nested (z)
        y = obj.ext_method (z);
      end
    end
    function r = inline_helper (obj, x)
      r = x + 1;
    end
    r = ext_method (obj, x)
  end
  methods (Static)
    function r = build (x)
      r = Widget.static_ext (x);
    end
    r = static_ext (x)
  end
end
"##;
    let ext_method = r##"function r = ext_method (obj, x)
  r = obj.inline_helper (x);
  r = Widget.static_ext (r);
  r = secret_helper (r);
end
"##;
    let static_ext = "function r = static_ext (x)\n  r = secret_helper (x);\nend\n";
    let priv_fn = "function r = secret_helper (x)\n  r = Widget.build (x);\nend\n";
    let pkg_cls = r##"classdef Box
  methods (Static)
    r = make (x)
  end
end
"##;
    let pkg_make = "function r = make (x)\n  r = x;\nend\n";
    let other_priv = "function r = secret_helper (x)\n  r = x;\nend\n";
    let caller = r##"function out = main (x)
  w = Widget ();
  out = w.ext_method (x);
  out = pkg.Box.make (out);
end
"##;
    let files = [
        ("@Widget/Widget.m", widget),
        ("@Widget/ext_method.m", ext_method),
        ("@Widget/static_ext.m", static_ext),
        ("@Widget/private/secret_helper.m", priv_fn),
        ("other/private/secret_helper.m", other_priv),
        ("+pkg/@Box/Box.m", pkg_cls),
        ("+pkg/@Box/make.m", pkg_make),
        ("main.m", caller),
    ];
    let facts = [
        r#"{"caller":"@Widget/Widget.m:Widget.run","callee":"@Widget/ext_method.m:ext_method","line":4,"kind":"call","tag":"INFERRED","strategy":"same-class"}"#,
        r#"{"caller":"@Widget/Widget.m:nested","callee":"@Widget/ext_method.m:ext_method","line":7,"kind":"call","tag":"INFERRED","strategy":"same-class"}"#,
        r#"{"caller":"@Widget/Widget.m:Widget.build","callee":"@Widget/static_ext.m:static_ext","line":17,"kind":"call","tag":"INFERRED","strategy":"same-class"}"#,
        r#"{"caller":"@Widget/ext_method.m:ext_method","callee":"@Widget/Widget.m:Widget.inline_helper","line":2,"kind":"call","tag":"INFERRED","strategy":"same-class"}"#,
        r#"{"caller":"@Widget/ext_method.m:ext_method","callee":"@Widget/static_ext.m:static_ext","line":3,"kind":"call","tag":"INFERRED","strategy":"same-class"}"#,
        r#"{"caller":"@Widget/ext_method.m:ext_method","callee":"@Widget/private/secret_helper.m:secret_helper","line":4,"kind":"call","tag":"INFERRED","strategy":"same-directory"}"#,
        r#"{"caller":"@Widget/private/secret_helper.m:secret_helper","callee":"@Widget/Widget.m:Widget.build","line":2,"kind":"call","tag":"INFERRED","strategy":"same-class"}"#,
        r#"{"caller":"main.m:main","callee":"@Widget/ext_method.m:ext_method","line":3,"kind":"call","tag":"INFERRED","strategy":"typed-variable"}"#,
        r#"{"caller":"main.m:main","callee":"+pkg/@Box/make.m:make","line":4,"kind":"call","tag":"INFERRED","strategy":"package"}"#,
    ];
    all("class_folder", &files, &facts, &[]);
}
