//! PowerShell CST grammar, lexer, and fact extraction coverage.
//!
//! Pins the general PowerShell syntax, lexer escape/boundary rules, and CST
//! fact extraction fixes that eliminate CST degradation and differential losses.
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
#[path = "../src/deep_integration.rs"]
mod deep_integration;
#[path = "../src/deep_facts/mod.rs"]
mod deep_facts;

use deep_integration::Lang;

#[test]
fn powershell_cst_parses_modern_syntax_without_errors() {
    let source = r#"
param
(
    [ValidateNotNullOrEmpty()]
    [string]$Name = "café"
)

Describe "Modern PowerShell syntax" -Tag @("CI") {
    BeforeAll {
        $script:map = @{
            Class = 'System'
            Begin = 'a', 'b', 'c'
            End   = 1..3 | ForEach-Object { $_ }
        }
        $items = @(Get-ChildItem . | Where-Object { $_.Length -gt 0 })
    }

    It "handles switches, operators, paths, and redirections" -Skip:(!$IsWindows) {
        { Push-Location .. } | Should -Not -Throw
        { Push-Location / } | Should -Not -Throw
        $x = $null ?? 1
        $x ??= 2
        $v = $obj?.ForEach({ $_ })
        $idx = ${arr}?[0]
        $inv = -bnot 0x0f
        $cond = $true ? 'yes' : 'no'
        $out = & "$PSHOME\pwsh.exe" -c 'ok' 2>&1 | ? { $_ }
        Test-Path function:\prompt | Should -Not -BeNullOrEmpty
        [Assembly.Foo.Consumer]::Run() | Out-Null
    }
}

function curl.exe {
    process { 'ok' }
    clean { 'done' }
}
"#;
    let cst = deep_integration::parse_file(source.as_bytes(), Lang::PowerShell).expect("a deep parse");
    assert_eq!(cst.errors, 0, "expected 0 CST parse errors on modern PowerShell constructs");
    assert_eq!(deep::language_for("script.ps1").map(|l| l.name), Some("powershell"));
    assert_eq!(deep::language_for("module.psm1").map(|l| l.name), Some("powershell"));
}

#[test]
fn powershell_lexer_strings_and_statement_boundaries_stay_intact() {
    let source = r#"
$p1 = "$TestDrive\testFile.txt".Replace("/", "\")
$p2 = 'a\path\' + 'it''s ok'
$p3 = "bytes=$largerFileSize-"
$p4 = "nested $(Get-Item "foo") end"
$var = Get-ChildItem .
$var.Name.Length | Should -BeGreaterThan 0
. $PSScriptRoot\CheckRequirements.ps1 > $null
. $PSScriptRoot\ConsoleMode.ps1
Push-Location ..
$after = 1
$j = Write-Output Hi &
Invoke-Item -Path ~
$done = 2
function from_begin { [cmdletbinding()]param() begin { Write-Output $input } }
"#;
    let lang = langs::by_content("ps1", source.as_bytes()).expect("PowerShell lang");
    let lex = parser::parse(source.as_bytes(), lang);
    // Single-line function with `[cmdletbinding()]param()` must not invent bogus symbols.
    assert!(
        !lex.symbols.iter().any(|s| matches!(s.name.as_str(), "cmdletbinding" | "param")),
        "unexpected invented symbol: {:?}",
        lex.symbols.iter().map(|s| &s.name).collect::<Vec<_>>()
    );
    let module = &lex.symbols[0];
    // Backslash before quote must not swallow subsequent assignments.
    assert!(module.events.contains(r#"["a",3,["p2"],"#), "p2 missing: {}", module.events);
    // Variable interpolation stops before `-`.
    assert!(module.events.contains(r#"["n","largerfilesize"]"#), "largerfilesize missing: {}", module.events);
    assert!(!module.events.contains(r#"["n","largerfilesize-"]"#), "stray dash in var: {}", module.events);
    // Trailing `.`, `..`, `&`, `~`, and dot-sourcing `. path` must not merge lines.
    assert!(!module.events.contains("get-childitem.var"), "dot merged lines: {}", module.events);
    assert!(!module.events.contains("null.psscriptroot"), "dot-source merged lines: {}", module.events);
    assert!(module.events.contains(r#"["a",11,["after"],"#), "after missing after ..: {}", module.events);
    assert!(module.events.contains(r#"["a",14,["done"],"#), "done missing after ~: {}", module.events);
}

#[test]
fn powershell_deep_facts_cover_targets_blocks_and_calls() {
    let source = r#"
BeforeAll {
    $script:repoRoot = (Resolve-Path "..").Path
}
$backup.RegistryKeys[0].Values[0].Data = @(256)
$script:ConcurrentKey | Add-Member ScriptMethod Close { $this.Closed = $true }
$C1::Setter = 3
$this::si = 1001
$x ??= 42
Invoke-Command $session { ${function:Get-Command} = $oldGetCommand }
$t, $null = Add-Type -PassThru @"
public class T {}
"@
1..4 | ForEach-Object { New-CimInstance -Namespace root/default -Property @{
    id = "$_"
} }
$buf = New-Object byte[] 4096
"#;
    let cst = deep_integration::parse_file(source.as_bytes(), Lang::PowerShell).expect("a deep parse");
    assert_eq!(cst.errors, 0, "expected 0 parse errors");
    let deep = deep_facts::extract(source.as_bytes(), &cst, Lang::PowerShell);
    let module = &deep.symbols[0];
    assert!(module.events.contains(r#"["backup.registrykeys.values.data"]"#), "missing indexed LHS: {}", module.events);
    assert!(module.events.contains(r#"["self.closed"]"#), "missing $this.Closed target: {}", module.events);
    assert!(module.events.contains(r#"["c1.setter"]"#), "missing $C1::Setter target: {}", module.events);
    assert!(module.events.contains(r#"["self.si"]"#), "missing $this::si target: {}", module.events);
    assert!(module.events.contains(r#"["x"]"#), "missing ??= target: {}", module.events);
    assert!(module.events.contains(r#"["function.get-command"]"#), "missing braced var target: {}", module.events);
    assert!(module.events.contains(r#"["t"]"#), "missing $t,$null target: {}", module.events);
    assert!(module.calls.iter().any(|c| c.path == "byte"), "missing byte[] call: {:?}", module.calls);
}
