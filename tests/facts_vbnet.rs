//! Visual Basic facts: what the line reader and the CST write for the same
//! source, and that the audit finds nothing the CST lost.
//!
//! Run with `cargo test --features "deep parser" --test facts_vbnet`.
#![cfg(all(feature = "deep", feature = "parser"))]

use std::process::Command;

/// The rows of the graph of one file, read by `reader`. The default reader
/// compares both and falls back to the lines if the tree lost a fact.
fn build(name: &str, body: &str, reader: Option<&str>) -> String {
    let folder = format!("rg-vbnet-{}-{name}{}", std::process::id(), reader.unwrap_or("--both"));
    let dir = std::env::temp_dir().join(folder);
    std::fs::create_dir_all(&dir).expect("a temporary directory");
    std::fs::write(dir.join("a.vb"), body).expect("the sample is written");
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

/// The CST reader is chosen for `body`, both readers write `facts`, and
/// neither writes one of `absent`.
#[track_caller]
fn both(name: &str, body: &str, facts: &[&str], absent: &[&str]) {
    let audited = build(name, body, None);
    assert!(audited.contains(r#""fallbacks":0"#), "{name} falls back:\n{audited}");
    for reader in ["--lexer", "--deep"] {
        let graph = build(name, body, Some(reader));
        for fact in facts {
            assert!(graph.contains(fact), "{reader} writes no {fact} in:\n{graph}");
        }
        for fact in absent {
            assert!(!graph.contains(fact), "{reader} writes {fact} in:\n{graph}");
        }
    }
}

#[test]
fn a_conversion_is_what_it_converts_and_an_element_is_its_array() {
    let body = "Class A
    Private items(4) As Byte
    Function F(ByVal x As Object) As Integer
        Dim n = CType(x, Integer)
        items(1) = CByte(n)
        F = G(items(2))
    End Function
End Class
";
    let facts = [
        r#"["a",4,["n"],["n","x"],0],["a",5,["items"],["n","n"],1],["a",6,["f"],["c",0,0,[["n","items"]]],0],["r",7,["n","f"]]"#,
        r#""calls":[["g",6,null,null,0]]"#,
    ];
    both("convert", body, &facts, &["ctype", "cbyte", r#"["items",5"#]);
}

#[test]
fn a_call_after_an_operator_word_is_only_the_call() {
    let body = "Class A
    Protected Overrides Sub Dispose(ByVal disposing As Boolean)
        If disposing AndAlso (part IsNot Nothing) Then part.Dispose()
        MyBase.Dispose(disposing)
        Me.Owner.Text = \"a\"
        Part(Num).Name = [Default]
    End Sub
End Class
";
    let facts = [
        r#"["b"],["x",3,["c",0,["n","part"],[]]],["j"],["x",4,["c",1,["n","mybase"],[["n","disposing"]]]],["a",5,["self.owner.text"],0,0]"#,
        r#"["a",6,["part.name"],["n","default"],1]"#,
        r#""calls":[["part.dispose",3,null,null,0],["mybase.dispose",4,null,null,0],["part",6,null,null,0]]"#,
    ];
    both("words", body, &facts, &["andalso"]);
}

#[test]
fn a_property_is_one_symbol_and_its_accessors_are_arms() {
    let body = "Class A
    Property P As Integer
        Get
            Return Read()
        End Get
        Set(value As Integer)
            Store(value)
        End Set
    End Property
    Property Q As New List(Of Integer)
End Class
";
    let facts = [
        r#""a.vb:a.p","events":[["b"],["r",4,["c",0,0,[]]],["e"],["x",7,["c",1,0,[["n","value"]]]],["j"]]"#,
        r#"["a",10,["q"],["c",0,0,[]],0]"#,
    ];
    both("property", body, &facts, &[]);
}

#[test]
fn a_method_belongs_to_its_class_and_a_call_finds_it() {
    let body = "Namespace N.M
    Public Class C
        Public Sub New(a As Integer)
        End Sub
        Function G(x) As Integer
            Return x
        End Function
    End Class
    Module Demo
        Sub Q()
            Dim c = New C(1)
            c.G(2)
        End Sub
    End Module
End Namespace
";
    both("resolve", body, &[r#""a.vb:demo.q""#, r#"["c",11,"a.vb:c.new",null,1],["c.g",12,"a.vb:c.g",null,0]"#], &[]);
}

#[test]
fn a_bare_call_in_a_class_is_its_own_method_first() {
    let body = "Class A
    Sub Clear()
    End Sub
End Class
Class B
    Sub Clear()
    End Sub
    Sub Reset()
        Clear()
    End Sub
End Class
";
    both("member", body, &[r#"["clear",9,"a.vb:b.clear",null,0]"#], &[]);
}

#[test]
fn strings_handlers_lambdas_and_queries_hold_calls() {
    let body = "Sub Run()
    Dim s = $\"{Name(1)} and {Other(2):N2}\"
    Try
        Open()
    Catch ex As IOException When Retry(ex)
        Log(ex)
    Finally
        Close()
    End Try
    Visit(Sub(x)
              Use(x)
          End Sub)
    Dim q = From a In Load() Where Test(a) Select a.Name
    AddHandler b.Click, AddressOf OnClick
End Sub
";
    let facts = [
        r#"["a",2,["s"],["m",[["c",0,0,[0]],["c",1,0,[0]]]],0]"#,
        r#"["b"],["x",4,["c",2,0,[]]],["e"],["a",5,["ex"],0,0],["x",5,["c",3,0,[["n","ex"]]]],["x",6,["c",4,0,[["n","ex"]]]],["e"],["x",8,["c",5,0,[]]],["j"]"#,
        r#"["a",13,["a"],["c",7,0,[]],0]"#,
        r#"["a",14,["b.click"],["n","onclick"],1]"#,
        r#""a.vb:<anonymous>@10","events":[["x",11,["c",0,0,[["n","x"]]]]]"#,
    ];
    both("values", body, &facts, &[]);
}

#[test]
fn one_of_two_directive_branches_opens_the_block() {
    let body = "Sub Run()
#If DEBUG Then
    If One() Then
#Else
    If Two() Then
#End If
        Three()
    End If
    x = 1 : y = Four()
    Using r = OpenFile(\"a\")
        r.Read
    End Using
End Sub
";
    let calls = r#""calls":[["one",3,null,null,0],["three",7,null,null,0],["four",9,null,null,0],["openfile",10,null,null,0],["r.read",11,null,null,0]]"#;
    both("branches", body, &[calls], &[]);
}

/// Clauses outside the statement they divide, as in a file cut in two. The tree
/// has an error there, so the default reader takes the lines.
#[test]
fn clauses_without_a_block_are_read() {
    let body = "Else
    One()
Case Two()
    Three()
Catch
End If
End Sub
";
    for reader in ["--lexer", "--deep"] {
        let graph = build("stray", body, Some(reader));
        let calls = r#""calls":[["one",2,null,null,0],["two",3,null,null,0],["three",4,null,null,0]]"#;
        assert!(graph.contains(calls), "{reader} writes no {calls} in:\n{graph}");
    }
}

#[test]
fn enum_members_are_recorded_without_becoming_calls() {
    let body = "Class A
    Private Enum Mode As Byte
        Idle
        Run = 1
        Fast = Run Or 2
    End Enum
End Class
";
    let facts = [
        r#""a.vb:a.mode","name":"mode","owner":"a""#,
        r#""a.vb:<module>","events":[["x",3,["n","idle"]],["a",4,["run"],0,0],["a",5,["fast"],["n","run"],0]]"#,
        r#""calls":[]"#,
    ];
    both("enum_members", body, &facts, &[]);
}

#[test]
fn partial_class_fields_resolve_across_files() {
    let files = [
        (
            "MyButton.vb",
            "Class MyButton
    Sub PerformClick()
    End Sub
End Class
",
        ),
        (
            "Form1.Designer.vb",
            "Partial Class Form1
    Friend WithEvents Button1 As MyButton
    Private Sub InitializeComponent()
        Me.Button1 = New MyButton()
    End Sub
End Class
",
        ),
        (
            "Form1.vb",
            "Partial Class Form1
    Sub Handler()
        Me.Button1.PerformClick()
        Button1.PerformClick()
    End Sub
End Class
",
        ),
    ];
    let facts = [
        r#"["self.button1.performclick",3,"MyButton.vb:mybutton.performclick",null,0]"#,
        r#"["button1.performclick",4,"MyButton.vb:mybutton.performclick",null,0]"#,
    ];
    both_many("partial_field", &files, &facts, &[]);
}

fn build_many(name: &str, files: &[(&str, &str)], reader: Option<&str>) -> String {
    let folder = format!("rg-vbnet-{}-{name}{}", std::process::id(), reader.unwrap_or("--both"));
    let dir = std::env::temp_dir().join(folder);
    let _ = std::fs::remove_dir_all(&dir);
    for (rel, body) in files {
        let path = dir.join(rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("a parent directory");
        }
        std::fs::write(&path, body).expect("the sample is written");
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

#[track_caller]
fn both_many(name: &str, files: &[(&str, &str)], facts: &[&str], absent: &[&str]) {
    let audited = build_many(name, files, None);
    assert!(audited.contains(r#""fallbacks":0"#), "{name} falls back:\n{audited}");
    for reader in ["--lexer", "--deep"] {
        let graph = build_many(name, files, Some(reader));
        for fact in facts {
            assert!(graph.contains(fact), "{reader} writes no {fact} in:\n{graph}");
        }
        for fact in absent {
            assert!(!graph.contains(fact), "{reader} writes {fact} in:\n{graph}");
        }
    }
}

#[test]
fn handles_clause_binds_events_to_handler() {
    let body = "Class Form1
    Private WithEvents btn As Button
    Private Sub OnClick(sender As Object, e As EventArgs) Handles btn.Click, Me.Load
        Run()
    End Sub
End Class
";
    let facts = [
        r#"["a",3,["btn.click"],["n","onclick"],1],["a",3,["self.load"],["n","onclick"],1]"#,
        r#""a.vb:form1.onclick","events":[["x",4,["c",0,0,[]]]]"#,
    ];
    both("handles", body, &facts, &[]);
}

#[test]
fn partial_classes_resolve_calls_across_files() {
    let files = [
        (
            "a.vb",
            "Partial Public Class Ops
    Public Sub Run()
        Helper()
        Me.Helper()
    End Sub
End Class
",
        ),
        (
            "b.vb",
            "Partial Public Class Ops
    Public Sub Helper()
    End Sub
End Class
",
        ),
    ];
    let facts = [
        r#"["helper",3,"b.vb:ops.helper",null,0]"#,
        r#"["self.helper",4,"b.vb:ops.helper",null,0]"#,
    ];
    both_many("partial", &files, &facts, &[]);
}

#[test]
fn cross_file_inheritance_mybase_and_type_calls_resolve() {
    let files = [
        (
            "base.vb",
            "Public Class BaseFile
    Public Sub New(x As Integer)
    End Sub
    Public Sub WriteData()
    End Sub
End Class
",
        ),
        (
            "helper.vb",
            "Public Class Helper
    Public Shared Function Format(x As Integer) As String
        Return \"\"
    End Function
End Class
",
        ),
        (
            "child.vb",
            "Public Class ChildFile
    Inherits BaseFile
    Public Sub New(x As Integer)
        MyBase.New(x)
    End Sub
    Public Sub Work(other As BaseFile)
        WriteData()
        other.WriteData()
        Helper.Format(1)
    End Sub
End Class
",
        ),
    ];
    let facts = [
        r#"["mybase.new",4,"base.vb:basefile.new",null,1]"#,
        r#"["writedata",7,"base.vb:basefile.writedata",null,0]"#,
        r#"["other.writedata",8,"base.vb:basefile.writedata",null,0]"#,
        r#"["helper.format",9,"helper.vb:helper.format",null,0]"#,
    ];
    both_many("inherit_and_type", &files, &facts, &[]);
}

#[test]
fn line_input_is_read_as_input_and_not_a_call_to_its_variable() {
    let body = "Sub Run()
    Dim s As String
    Line Input #1, s
    Line Input #handle, s
End Sub
";
    let facts = [
        r#"["x",3,["c",0,0,[0,["n","s"]]]],["x",4,["c",1,0,[["n","handle"],["n","s"]]]]"#,
        r#""calls":[["input",3,null,null,0],["input",4,null,null,0]]"#,
    ];
    both("line_input", body, &facts, &[r#"["calls":[["line""#, r#"["calls":[["s""#]);
}

#[test]
fn ambiguous_cross_file_vb_type_stays_unresolved() {
    let files = [
        (
            "dir1/dup.vb",
            "Public Class Dup
    Public Shared Sub Run()
    End Sub
End Class
",
        ),
        (
            "dir2/dup.vb",
            "Public Class Dup
    Public Shared Sub Run()
    End Sub
End Class
",
        ),
        (
            "caller.vb",
            "Public Class Caller
    Public Sub Go()
        Dup.Run()
    End Sub
End Class
",
        ),
    ];
    both_many("ambiguous_vb", &files, &[r#"["dup.run",3,null,null,0]"#], &[]);
}

#[test]
fn basic_dialect_routines_pointers_subscripts_and_print_agree() {
    let body = r####"Namespace fb.demo
    Type Ctx field=1
        As Ctx Ptr prev, next
    End Type
    Private Sub Init() Constructor
        Dim As Ctx Ptr cur = New Ctx()
        cur->next[0] = Fetch(@cur)
        flags or= 1
        flags or = 2
    End Sub
    Function Ctx.NextItem(ByVal it As Any Ptr Ptr) As Ctx Ptr Static
        /' ignored comment
        If old Then
        '/
        Select Case As Const cur->id
        Case 1
            Print "ok";
            Print #h,
            Print Using "###"; x, Format(it)
            ?Helper(x)
        End Select
        If Open(path, For Input, As #h) = 0 Then
            Return cur->GetNext(*it)
        End If
    End Function
End Namespace
"####;
    let facts = [
        r#""a.vb:init""#,
        r#""a.vb:ctx.nextitem""#,
        r#"["fetch",7,null,null,0]"#,
        r#"["format",19,null,null,0]"#,
        r#"["helper",20,null,null,0]"#,
        r#"["cur.getnext",23,null,null,0]"#,
    ];
    both("basic_dialect", body, &facts, &[r#"["ptr""#, r#"["or""#, r#"["next""#]);
}

#[test]
fn vb_type_imports_and_alias_imports_resolve_and_stay_honest() {
    let files = [
        (
            "ExceptionUtils.vb",
            "Namespace Demo.Services
    Friend NotInheritable Class ExceptionUtils
        Friend Shared Function MakeErr(x As Integer) As Exception
            Return Nothing
        End Function
        Friend Shared Function SharedName() As Integer
            Return 1
        End Function
        Private Shared Function Secret() As Integer
            Return 0
        End Function
    End Class
End Namespace
",
        ),
        (
            "OtherUtils.vb",
            "Namespace Demo.Services
    Friend NotInheritable Class OtherUtils
        Friend Shared Function SharedName() As Integer
            Return 2
        End Function
    End Class
End Namespace
",
        ),
        (
            "Caller.vb",
            "Imports Demo.Services.ExceptionUtils
Imports Demo.Services.OtherUtils
Imports ExAlias = Demo.Services.ExceptionUtils
Class Caller
    Sub Run()
        MakeErr(1)
        ExAlias.MakeErr(2)
        SharedName()
        Secret()
    End Sub
End Class
",
        ),
    ];
    let facts = [
        r#"["makeerr",6,"ExceptionUtils.vb:exceptionutils.makeerr",null,0]"#,
        r#"["exalias.makeerr",7,"ExceptionUtils.vb:exceptionutils.makeerr",null,0]"#,
        r#"["sharedname",8,null,null,0]"#,
        r#"["secret",9,null,null,0]"#,
    ];
    both_many("vb_type_imports", &files, &facts, &[]);
}

#[test]
fn vb_module_bare_calls_resolve_across_files_and_leave_ambiguity_unresolved() {
    let files = [
        (
            "ModHex.vb",
            "Public Module ModHex
    Public Function GetHex(x As Integer) As String
        Return \"\"
    End Function
    Public Function GetHex(x As Long) As String
        Return \"\"
    End Function
    Public Sub Collide()
    End Sub
    Private Sub HiddenHelper()
    End Sub
End Module
",
        ),
        (
            "ModOther.vb",
            "Public Module ModOther
    Public Sub Collide()
    End Sub
End Module
",
        ),
        (
            "PlainClass.vb",
            "Public Class PlainClass
    Public Shared Sub ClassOnly()
    End Sub
End Class
",
        ),
        (
            "User.vb",
            "Class User
    Sub Run()
        GetHex(1)
        Collide()
        HiddenHelper()
        ClassOnly()
    End Sub
End Class
",
        ),
    ];
    let facts = [
        r#"["gethex",3,"ModHex.vb:modhex.gethex",null,0]"#,
        r#"["collide",4,null,null,0]"#,
        r#"["hiddenhelper",5,null,null,0]"#,
        r#"["classonly",6,null,null,0]"#,
    ];
    both_many("vb_module_bare", &files, &facts, &[]);
}

#[test]
fn xml_literals_constructor_var_and_for_each_query_agree() {
    let body = r####"Public Class Builder
    Private constructor As Object
    Public Sub Build(items As Object, tag As String)
        Dim constructor As Object = MakeCtor()
        Debug.Assert(constructor IsNot Nothing)
        Dim doc =
<compilation>
    <file><![CDATA[
        <Attr>
        Class Inner
        End Class
    ]]></file>
</compilation>
        Dim pi = <?xml-stylesheet type="text/xsl" href="a.xsl"?>
        Dim dyn = <<%= tag %>/>
        Dim nested = <items><%= From i In items Select <item><%= i.@id %></item> %></items>
        For Each item In From i In items
                         Where i.Count > 0
                         Select i
            Consume(item)
        Next
    End Sub
End Class
"####;
    let facts = [
        r#""a.vb:builder.build""#,
        r#"["makector",4,null,null,0]"#,
        r#"["debug.assert",5,null,null,0]"#,
        r#"["consume",20,null,null,0]"#,
    ];
    both("xml_ctor_for_query", body, &facts, &[r#""a.vb:builder.constructor""#]);
}
