//! C# facts: what an expression writes, from the lexer and, in a build that has
//! it, from the CST. The CST may know more about a value than the lexer does, never less.

use std::process::Command;

/// The symbols and flows one reader writes for `body`.
fn build(name: &str, body: &str, reader: &str) -> String {
    let dir = std::env::temp_dir().join(format!("rg-csharp-{}-{name}{reader}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a temporary directory");
    std::fs::write(dir.join("a.cs"), body).expect("the sample is written");
    let out = Command::new(env!("CARGO_BIN_EXE_rust-graph"))
        .args(["build", dir.to_str().expect("a UTF-8 path"), "--no-cache", reader, "--stdout"])
        .output()
        .expect("the binary runs");
    std::fs::remove_dir_all(&dir).expect("the directory is removed");
    assert!(out.status.success(), "{reader} ends with {}", out.status);
    let graph = String::from_utf8(out.stdout).expect("UTF-8 output");
    let kept: Vec<&str> = graph.lines().filter(|line| line.contains("\"id\":") || line.contains("\"events\":")).collect();
    kept.join("\n")
}

/// Checks `body` with every reader: what the record holds and what it does not.
#[track_caller]
fn check(name: &str, body: &str, facts: &[&str], absent: &[&str]) {
    let readers: &[&str] = if cfg!(all(feature = "deep", feature = "parser")) { &["--lexer", "--deep"] } else { &["--lexer"] };
    for reader in readers {
        let record = build(name, body, reader);
        for fact in facts {
            assert!(record.contains(fact), "{reader}: no {fact} in:\n{record}");
        }
        for fact in absent {
            assert!(!record.contains(fact), "{reader}: {fact} in:\n{record}");
        }
    }
}

#[test]
fn a_member_is_the_statement_behind_its_name() {
    let body = r##"public class Order(int id) : Base, IRow
{
    private int a = 1, b = Load(2);
    static Func<int, int> pick = x => Fit(x);
    public string Name { get; } = Clean(3);
    public int Total => Sum(4);
    int IRow.Rank<T>() where T : class { return Weigh(5); }
}
"##;
    let facts = [
        r#"["a"],["t",[0,["m",[["n","b"],["c","#, r#"["Load",3"#, r#"["Fit",4"#, r#"["Clean",5"#, r#"["Sum",6"#, r#"["Weigh",7"#,
        r#"["r",4,["c",0,0,[["n","x"]]]]"#,
    ];
    check("member", body, &facts, &[r#"["Rank""#, r#"["Order""#, r#"["IRow.Rank""#]);
}

#[test]
fn an_assignment_binds_every_name_on_its_left() {
    let body = r##"class A
{
    void Set()
    {
        (int left, var right) = Halve(1);
        var made = flag ? Make(2) : null;
        foreach (var (key, value) in Rows(3)) Use(key);
        info = new Position(4) with { Index = 1 };
        made = new global::App.Box(5);
        Handler.Done += (sender, e) => Close(6);
        count ??= Total(7);
    }

    int Add(List<Row> rows, ref int count) { return Sum(rows, count); }
}
"##;
    let facts = [
        r#"["left","right"],["c","#, r#"["key","value"],["c","#, r#"["made"],["m",[["n","flag"],["c","#, r#"["Make",6"#,
        r#"["info"],["m",[["c","#, r#"["global.App.Box",9"#, r#"["Close",10"#, r#"["r",10,["c",0,0,[0]]]"#, r#"["a",11,["count"],["c","#,
        r#""params":["rows","count"]"#,
    ];
    check("bind", body, &facts, &[]);
}

#[test]
fn a_query_and_a_switch_are_values() {
    let body = r##"class A
{
    object Read(object row)
    {
        var rows = from item in Load(1) where Ok(item) select Map(item);
        return row switch
        {
            Order { Total: > 100, Name: "a" or "b" } => High(2),
            > 1 and < 3 => Low(3),
            not null => Mid(4),
            _ => throw new RateError(5),
        };
    }
}
"##;
    let facts = [
        r#"["rows"],["m",[["#, r#"["Load",5"#, r#"["Ok",5"#, r#"["Map",5"#, r#"["High",8"#, r#"["Low",9"#, r#"["Mid",10"#, r#"["RateError",11"#,
    ];
    check("query", body, &facts, &[r#"["from""#, r#"["select""#, r#"["and""#]);
}

#[test]
fn an_enum_member_is_a_statement() {
    let body = "enum Mode\n{\n    None,\n    Fast = Limit.Low,\n    [Old(1)]\n    Slow = 3,\n}\n\nclass Next { }\n";
    check("enum", body, &[r#"["x",3,["n","None"]]"#, r#"["a",4,["Fast"],["n","Limit.Low"],0]"#, r#""name":"Next""#], &[r#""name":"None""#]);
}

#[test]
fn a_verbatim_name_is_not_a_keyword() {
    let body = r##"class A
{
    private @class Value { get; set; }
    void Set(int @this)
    {
        Take(@this);
        var kind = @delegate.Method;
        o.@event = 1;
    }
}
"##;
    let facts = [r#"["n","this"]"#, r#"["kind"],["n","delegate.Method"]"#, r#"["o.event"]"#];
    check("verbatim", body, &facts, &[r#""name":"Value""#, r#""name":"kind""#, r#"["n","self"]"#, "@"]);
}

#[test]
fn preprocessor_split_branches_keep_facts() {
    let body = r##"class PreprocessorCases
{
#if NET
    public object? Key
#else
    private object? Key
#endif
    { get; set; }

    private static bool Enabled => Query(
        "flag",
#if WASI
        true);
#else
        false);
#endif

#if NET
    private readonly int _a;
    public PreprocessorCases(int a)
#else
    private readonly long _a;
    public PreprocessorCases(long a)
#endif
    {
        _a = (int)a;
    }

    bool Check(int x, int y)
    {
        if (x == 0)
        {
            return false;
        }
#if MT
        else if (x > 0 &&
#else
        else if (y == 0 &&
#endif
            TryStart(x))
        {
            return true;
        }
        return false;
    }

    void Compute(bool ok)
    {
        if (ok)
        {
#if DEBUG
            StepA();
        }
        else
        {
            StepB();
        }
#else
            goto Done;
        }
#endif
        if (ok)
        {
            AdjustDbl(1);
        }
    Done:;
    }
}
"##;
    let facts = [
        r#"["n","private"]"#,
        r#"["n","false"]"#,
        r#""name":"PreprocessorCases""#,
        r#"["TryStart","#,
        r#"["AdjustDbl","#,
    ];
    check("preprocessor_split_branches", body, &facts, &[]);
}

#[test]
fn linq_tuple_from_and_branch_tail_keep_facts() {
    let body = r##"class QueryAndBranch
{
    object Run(bool ok)
    {
        var items = from (int min, int max) pair in Load(1) select Format(pair.min, pair.max);
        bool enabled =
#if A
            CheckA(ok);
#else
            CheckB(ok);
#endif
        var msg = ok ? Make(2)
#if A
            : FallbackA(3);
#else
            : FallbackB(4);
#endif
        return Combine(items, enabled, msg);
    }

    int Value()
#if A
        => Left(5);
#else
        => Right(6);
#endif
}
"##;
    let facts = [
        r#"["Load","#,
        r#"["Format","#,
        r#"["CheckA","#,
        r#"["CheckB","#,
        r#"["FallbackA","#,
        r#"["FallbackB","#,
        r#"["Left","#,
        r#"["Right","#,
    ];
    check("linq_tuple_and_branch_tail", body, &facts, &[r#"["from""#]);
}

#[test]
fn interpolated_strings_keep_simple_and_complex_holes() {
    let body = r##"class Strings
{
    string Render(int count, User user)
    {
        var a = $"count={count}, name={user.Name,10:G}";
        var b = $"computed={Format(count + 1)} and {user.Id}";
        return Join(a, b);
    }
}
"##;
    let facts = [
        r#"["n","count"]"#,
        r#"["n","user.Name"]"#,
        r#"["Format","#,
        r#"["n","user.Id"]"#,
        r#"["Join","#,
    ];
    check("interpolated_holes", body, &facts, &[]);
}

#[cfg(all(feature = "deep", feature = "parser"))]
#[test]
fn long_line_with_block_lambda_stays_deep() {
    let long_literal = "x".repeat(17_000);
    let body = format!(
        "class Big\n{{\n    const string Data = \"{long_literal}\";\n    void Run()\n    {{\n        Apply(x => {{ Handle(x); }});\n    }}\n}}\n"
    );
    let dir = std::env::temp_dir().join(format!("rg-csharp-{}-long-line-deep", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a temporary directory");
    std::fs::write(dir.join("a.cs"), &body).expect("the sample is written");
    let out = Command::new(env!("CARGO_BIN_EXE_rust-graph"))
        .env("RG_AUDIT", "1")
        .args(["build", dir.to_str().expect("a UTF-8 path"), "--no-cache", "--stdout"])
        .output()
        .expect("the binary runs");
    std::fs::remove_dir_all(&dir).expect("the directory is removed");
    assert!(out.status.success(), "auto build ends with {}", out.status);
    let stderr = String::from_utf8(out.stderr).expect("UTF-8 stderr");
    assert!(stderr.contains("1 deep, 0 lexer"), "expected deep parser, got:\n{stderr}");
}

#[test]
fn preprocessor_split_constructs_merge_both_arms_without_errors() {
    let body = r##"#if NET
public class SplitBox : BaseA
#else
internal class SplitBox : BaseB
#endif
{
    public string Render(int value, int[] items)
    {
        string text =
#if NET
            string.Create(CultureA(),
#else
            FormattableString.Invariant(
#endif
                $"v={value}");

#if NET
        foreach (int item in items)
#else
        for (int i = 0; i < items.Length; i++)
#endif
        {
            Accumulate(value);
        }

        return FinalizeText(text,
#if NET
            OptionA());
#else
            OptionB());
#endif
    }

    public int AfterSplit(int x)
    {
        return Transform(x);
    }
}
"##;
    let facts = [
        r#""name":"SplitBox""#,
        r#""name":"Render""#,
        r#""name":"AfterSplit""#,
        r#"["string.Create","#,
        r#"["CultureA","#,
        r#"["FormattableString.Invariant","#,
        r#"["Accumulate","#,
        r#"["FinalizeText","#,
        r#"["OptionA","#,
        r#"["OptionB","#,
        r#"["Transform","#,
    ];
    check("pp_split_merge", body, &facts, &[]);

    #[cfg(all(feature = "deep", feature = "parser"))]
    {
        let dir = std::env::temp_dir().join(format!("rg-csharp-{}-pp-split-audit", std::process::id()));
        std::fs::create_dir_all(&dir).expect("a temporary directory");
        std::fs::write(dir.join("a.cs"), body).expect("the sample is written");
        let out = Command::new(env!("CARGO_BIN_EXE_rust-graph"))
            .env("RG_AUDIT", "1")
            .env("RG_LOSSES", "1")
            .args(["build", dir.to_str().expect("a UTF-8 path"), "--no-cache", "--stdout"])
            .output()
            .expect("the binary runs");
        std::fs::remove_dir_all(&dir).expect("the directory is removed");
        assert!(out.status.success(), "auto build ends with {}", out.status);
        let stderr = String::from_utf8(out.stderr).expect("UTF-8 stderr");
        assert!(stderr.contains("1 deep, 0 lexer"), "expected deep parser, got:\n{stderr}");
        assert!(!stderr.contains("loss\t"), "unexpected loss row:\n{stderr}");
    }
}

#[test]
fn preprocessor_split_namespace_and_modifier_keeps_both_arm_events() {
    let body = r##"#if PUBLIC_API
namespace Demo.Public
{
    public
#else
using Demo.Public;
namespace Demo.Internal
{
    internal
#endif
    enum Kind
    {
        None = BaseKind.None,
        Fast = BaseKind.Fast,
    }
}
"##;
    let facts = [
        r#"["n","internal"]"#,
        r#"["n","enum"]"#,
        r#"["n","Kind"]"#,
        r#"["a",13,["None"],["n","BaseKind.None"],0]"#,
    ];
    check("pp_split_ns_mod", body, &facts, &[]);

    #[cfg(all(feature = "deep", feature = "parser"))]
    {
        let dir = std::env::temp_dir().join(format!("rg-csharp-{}-pp-ns-mod-audit", std::process::id()));
        std::fs::create_dir_all(&dir).expect("a temporary directory");
        std::fs::write(dir.join("a.cs"), body).expect("the sample is written");
        let out = Command::new(env!("CARGO_BIN_EXE_rust-graph"))
            .env("RG_AUDIT", "1")
            .env("RG_LOSSES", "1")
            .args(["build", dir.to_str().expect("a UTF-8 path"), "--no-cache", "--stdout"])
            .output()
            .expect("the binary runs");
        std::fs::remove_dir_all(&dir).expect("the directory is removed");
        assert!(out.status.success(), "auto build ends with {}", out.status);
        let stderr = String::from_utf8(out.stderr).expect("UTF-8 stderr");
        assert!(stderr.contains("1 deep, 0 lexer"), "expected deep parser, got:\n{stderr}");
        assert!(!stderr.contains("loss\t"), "unexpected loss row:\n{stderr}");
        let stdout = String::from_utf8(out.stdout).expect("UTF-8 stdout");
        assert_eq!(stdout.matches(r#""id":"a.cs:Kind""#).count(), 1, "expected deduplicated Kind symbol:\n{stdout}");
    }
}
