//! What both PowerShell readers write: the token reader and the CST walk build
//! one tree, and one writer records it.
//!
//! Run with `cargo test --features "deep parser" --test facts_powershell_readers`.
#![cfg(all(feature = "deep", feature = "parser"))]

use std::process::Command;

/// The rows of the graph of `files`, read by `reader`. The default reader
/// compares both and falls back to the tokens if the tree lost a fact.
fn build(name: &str, files: &[(&str, &str)], reader: Option<&str>) -> String {
    let folder = format!("rg-powershell-{}-{name}{}", std::process::id(), reader.unwrap_or("--both"));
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
    all(name, &[("a.ps1", body)], facts, absent);
}

#[test]
fn a_script_declares_functions_and_classes() {
    let body = r##"function script:Get-Thing([Parameter(Mandatory)][string]$Name, $By = (Get-Default)) { $Name }
filter Convert-It { process { $_ } }
function xyzzy`u{2195}($p) { $p }
class Tool : Base {
  [int] $N = (First)
  [Thread][Hidden()]$Shown
  Tool([int]$n) : base($n) { $this.N = $n }
  static [Tool] Make() { return [Tool]::new(1) }
}
enum Color { Red; Green = 2 }
workflow Start-Flow { Get-Thing 1 }
"##;
    let facts = [
        r#""name":"get-thing","owner":"","file":"a.ps1","line":1,"end_line":1,"kind":"function","lang":"PS1","params":["name","by"]"#,
        r#""name":"convert-it","owner":"","file":"a.ps1","line":2"#,
        r#""name":"tool","owner":"","file":"a.ps1","line":4,"end_line":9,"kind":"class","lang":"PS1","params":[],"bases":["base"]"#,
        r#""name":"tool","owner":"tool","file":"a.ps1","line":7,"end_line":7,"kind":"function","lang":"PS1","params":["n"]"#,
        r#""name":"make","owner":"tool","file":"a.ps1","line":8"#,
        r#""name":"color","owner":"","file":"a.ps1","line":10"#,
        r#""name":"start-flow","owner":"","file":"a.ps1","line":11"#,
        r#"["get-default",1,null,null,0]"#,
        r#"["a",7,["self.n"],["n","n"],0]"#,
        r#"["tool",8,"a.ps1:tool""#,
    ];
    both("declares", body, &facts, &[r#""name":"param""#, r#""name":"hidden""#, r#"["mandatory""#, r#""name":"script.get-thing""#]);
}

#[test]
fn a_call_is_followed_through_modules_and_scripts() {
    let body = r##"using module .\Lib\Tools.psm1
using namespace System.IO
. (Join-Path $PSScriptRoot 'b.ps1') > $null
Import-Module "$PSScriptRoot/Lib/More.psd1" -Force
Test-It
Get-LogPath
Get-More
hidden-it
"##;
    let files = [
        ("a.ps1", body),
        ("b.ps1", "function Get-LogPath { 'x' }\n"),
        ("Lib/Tools.psm1", "function Test-It { hidden-it }\nfunction hidden-it { }\nExport-ModuleMember -Function Test-It\n"),
        ("Lib/More.psm1", "function Get-More { 1 }\n"),
    ];
    let facts = [
        r#"["test-it",5,"Lib/Tools.psm1:test-it",null,0]"#,
        r#"["get-logpath",6,"b.ps1:get-logpath",null,0]"#,
        r#"["get-more",7,"Lib/More.psm1:get-more",null,0]"#,
        r#"["hidden-it",8,null,null,0]"#,
        r#"["hidden-it",1,"Lib/Tools.psm1:hidden-it",null,0]"#,
    ];
    all("modules", &files, &facts, &[r#"["import-module""#, r#"["using""#]);
}

#[test]
fn a_command_is_a_call_and_its_words_are_not() {
    let body = r##"Write-Log -Path $p "Finding $(Get-One 1) the $b.c file" Force $a.Name[0]
& $tool --flag $x 2>&1 >> (Get-Two)
Get-Item . | Where-Object { $_.Length -gt $min } | ForEach-Object { Remove-It $_ }
$text = @"
it's $(Get-Three) "quoted" { (
"@
$raw = @'
$(Not-Called) } "
'@
$o.(Get-Four)(5)
$type::($m[0])($q)
$o.{.ctor}()
[IO.Path]::Combine($a, $b)
<# Not-Called #> New-Object -TypeName Foo.Bar -ArgumentList $n # Not-Called
Get-Five `
  -Name $z
$after = 1
"##;
    let facts = [
        r#"["write-log",1,null,null,0]"#,
        r#"["get-one",1,null,null,0]"#,
        r#"["get-two",2,null,null,0]"#,
        r#"["remove-it",3,null,null,0]"#,
        r#"["get-three",5,null,null,0]"#,
        r#"["a",7,["raw"],0,0]"#,
        r#"["get-four",10,null,null,0]"#,
        r#"["io.path.combine",13,null,null,0]"#,
        r#"["foo.bar",14,null,null,0]"#,
        r#"["get-five",15,null,null,0]"#,
        r#"["k","name",["n","z"]]"#,
        r#"["a",17,["after"],0,0]"#,
    ];
    both("commands", body, &facts, &[r#"["not-called""#, r#"["finding""#, r#"["force""#, r#"["n","force"]"#]);
}

#[test]
fn new_object_type_parameter_abbreviations_make_a_constructor_call() {
    let body = r##"function F {
  $a = New-Object -Type Foo.Bar
  $b = New-Object -Typ Foo.Baz -ArgumentList $x
  $c = New-Object -TypeName Foo.Quux
  $d = New-Object Foo.Pos
  $e = New-Object -ComObject WScript.Shell
}
"##;
    let facts = [
        r#"["foo.bar",2,null,null,0]"#,
        r#"["foo.baz",3,null,null,0]"#,
        r#"["foo.quux",4,null,null,0]"#,
        r#"["foo.pos",5,null,null,0]"#,
        r#"["new-object",6,null,null,0]"#,
        r#"["a",2,["a"],["c",0,0,[]],0]"#,
        r#"["a",3,["b"],["c",1,0,[["k","argumentlist",["n","x"]]]],0]"#,
        r#"["a",6,["e"],["c",4,0,[["k","comobject",0]]],0]"#,
    ];
    both(
        "new-object-type",
        body,
        &facts,
        &[
            r#"["new-object",2,"#,
            r#"["new-object",3,"#,
            r#"["new-object",4,"#,
            r#"["new-object",5,"#,
            r#"["k","type","#,
            r#"["k","typ","#,
            r#"["k","typename""#,
            r#"["wscript"#,
        ],
    );
}

#[test]
fn a_statement_binds_branches_and_returns() {
    let body = r##"function Get-It($a, $list) {
  $x, $script:y = Split-It $a
  $x ??= 2
  if ($x -and (Test-One)) { return $x } elseif ($y) { throw "no" } else { $z = $a }
  foreach ($f in $list) { $f.Delete() }
  switch ($a) { 1 { Do-One } { $_ -gt 2 } { Do-Two } default { Do-Three } }
  try { Do-Four } catch [IO.IOException] { Write-It $_ } finally { Do-Five }
  for ($i = 0; $i -lt 3; $i++) { Do-Six $i }
  do { $n = Get-Next } while ($n)
  $map = @{ Key = $a; 'b c' = Get-Value }
  @{ id = $z }.Keys | Out-Null
  $map.Key
}
"##;
    let facts = [
        r#"["a",2,["x","y"],["c",0,0,[["n","a"]]],0]"#,
        r#"["test-one",4,null,null,0]"#,
        r#"["r",4,["n","x"]]"#,
        r#"["a",4,["z"],["n","a"],0]"#,
        r#"["a",5,["f"],["n","list"],0]"#,
        r#"["do-one",6,null,null,0]"#,
        r#"["do-two",6,null,null,0]"#,
        r#"["do-three",6,null,null,0]"#,
        r#"["write-it",7,null,null,0]"#,
        r#"["do-five",7,null,null,0]"#,
        r#"["do-six",8,null,null,0]"#,
        r#"["get-next",9,null,null,0]"#,
        r#"["get-value",10,null,null,0]"#,
        r#"["r",12,["n","map.key"]]"#,
    ];
    both("statements", body, &facts, &[r#"["split-it",3"#]);
}

#[test]
fn a_module_class_stays_visible_with_export_modulemember_and_aliases_resolve() {
    let body = r##"using module .\Lib\Tools.psm1
Import-Module -Global "$PSScriptRoot/Lib/More.psm1"
$a = New-Object Tool
$b = New-Object -Type Tool
$c = [Tool]::new()
$ws = New-Object -Com WScript.Shell
Test-It
Get-More
hidden-it
"##;
    let files = [
        ("a.ps1", body),
        (
            "Lib/Tools.psm1",
            "class Tool { Tool() {} }\nfunction Test-It { hidden-it }\nfunction hidden-it { }\nExport-ModuleMember -Function Test-It\n",
        ),
        ("Lib/More.psm1", "function Get-More { 1 }\n"),
    ];
    let facts = [
        r#"["tool",3,"Lib/Tools.psm1:tool""#,
        r#"["tool",4,"Lib/Tools.psm1:tool""#,
        r#"["tool",5,"Lib/Tools.psm1:tool""#,
        r#"["new-object",6,null,null,0]"#,
        r#"["test-it",7,"Lib/Tools.psm1:test-it",null,0]"#,
        r#"["get-more",8,"Lib/More.psm1:get-more",null,0]"#,
        r#"["hidden-it",9,null,null,0]"#,
    ];
    all("module_class_and_aliases", &files, &facts, &[r#"["wscript.shell""#]);
}

#[test]
fn typed_arrays_and_generic_collections_resolve_element_calls() {
    let body = r##"class Item {
  [string]Run() { return "ok" }
}
class Other {
  [string]Run() { return "other" }
}
class Holder {
  [Item[]]$items
  [System.Collections.Generic.List[Item]]$list
  [void]Walk() {
    foreach ($it in $this.items) { $it.Run() }
    foreach ($el in $this.list) { $el.Run() }
    $first = $this.items[0]
    $copy = $first
    $copy.Run()
  }
}
function Invoke-Items([Item[]]$argItems) {
  foreach ($a in $argItems) { $a.Run() }
  $made = [System.Collections.Generic.List[Item]]::new()
  foreach ($m in $made) { $m.Run() }
  $conflict = [Item]::new()
  $conflict = [Other]::new()
  $conflict.Run()
}
"##;
    let facts = [
        r#"["it.run",11,"a.ps1:item.run""#,
        r#"["el.run",12,"a.ps1:item.run""#,
        r#"["copy.run",15,"a.ps1:item.run""#,
        r#"["a.run",19,"a.ps1:item.run""#,
        r#"["m.run",21,"a.ps1:item.run""#,
        r#"["conflict.run",24,null,null,0]"#,
    ];
    both("typed_collections", body, &facts, &[]);
}

#[test]
fn export_modulemember_abbreviations_and_import_module_parameters() {
    let body = r##"Import-Module -Na "$PSScriptRoot/Lib/Alpha.psm1" -AsCustomObject
Import-Module -FullyQualifiedName "$PSScriptRoot/Lib/Beta.psm1"
Get-Alpha
Hidden-Alpha
Get-Beta
"##;
    let files = [
        ("a.ps1", body),
        (
            "Lib/Alpha.psm1",
            "function Get-Alpha { 1 }\nfunction Hidden-Alpha { 2 }\nExport-ModuleMember -Func Get-Alpha\n",
        ),
        (
            "Lib/Beta.psm1",
            "function Get-Beta { 3 }\nExport-ModuleMember -Variable OnlyVar\n",
        ),
    ];
    let facts = [
        r#"["get-alpha",3,"Lib/Alpha.psm1:get-alpha",null,0]"#,
        r#"["hidden-alpha",4,null,null,0]"#,
        r#"["get-beta",5,null,null,0]"#,
    ];
    all("export_and_import_params", &files, &facts, &[r#"["import-module""#]);
}
