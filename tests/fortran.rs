//! Fortran statement facts: what a statement writes, from the lexer and, in a
//! build that has it, from the CST. Both readers write one record.

use std::process::Command;

/// The flow record of `body`, one build per reader.
fn flows(file: &str, body: &str) -> String {
    let mut records = Vec::new();
    for reader in ["--lexer", "--deep"] {
        if reader == "--deep" && !cfg!(all(feature = "deep", feature = "parser")) {
            continue;
        }
        let dir = std::env::temp_dir().join(format!("rg-fortran-{}-{file}{reader}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("a temporary directory");
        std::fs::write(dir.join(file), body).expect("the sample is written");
        let out = Command::new(env!("CARGO_BIN_EXE_rust-graph"))
            .args(["build", dir.to_str().expect("a UTF-8 path"), "--no-cache", reader, "--stdout"])
            .output()
            .expect("the binary runs");
        std::fs::remove_dir_all(&dir).expect("the directory is removed");
        let graph = String::from_utf8(out.stdout).expect("UTF-8 output");
        let rows = ["\"id\":", "\"module\":", "\"events\":"];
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
fn a_declared_array_is_not_called() {
    let body = "\
      SUBROUTINE FOO( N, A )
      INTEGER N, I
      REAL A( N, * ), W
      DIMENSION W( 10 )
      DO 10 I = 1, N
         A( I, 1 ) = A( I, 2 ) + W( I ) + F( I )
   10 CONTINUE
      END
";
    let record = flows("a.f", body);
    holds(&record, &[
        r#""name":"foo","owner":"","file":"a.f","line":1,"end_line":8"#,
        r#"["b"],["a",5,["i"],["t",[0,["n","n"]]],0],["a",6,["a"],["m",[["n","a"],["n","w"],["c",0,0,[["n","i"]]]]],1],["j"]"#,
        r#""calls":[["f",6,"#,
    ]);
    assert!(!record.contains(r#"["a",6,null"#) && !record.contains(r#"["w",6"#), "{record}");
}

#[test]
fn a_continued_statement_is_read_whole_and_a_comment_not_at_all() {
    let body = "\
*     CALL NOTHING( X )
      SUBROUTINE BAR( X,
     $                Y )
C     IF( X ) CALL NOTHING
      IF( X.GT.0 .AND.
     $    LSAME( Y, 'N' ) ) THEN
         CALL BAZ( X, Y )
      ELSE IF( Y.EQ.0 ) THEN
         X = 1
      ELSE
         READ( 5, * ) X, Y
      END IF
      END
";
    let record = flows("b.f", body);
    holds(&record, &[
        r#""name":"bar","owner":"","file":"b.f","line":2,"end_line":13"#,
        r#""params":["x","y"]"#,
        r#"["x",5,["m",[["n","x"],["c",0,0,[["n","y"],0]]]]],["b"],["x",7,["c",1,0,[["n","x"],["n","y"]]]]"#,
        r#"["e"],["x",8,["n","y"]],["a",9,["x"],0,0],["e"],["f"],["a",11,["x","y"],["c",2,0,[0,0]],1],["j"]"#,
    ]);
    assert!(!record.contains("nothing"), "{record}");
}

#[test]
fn free_form_modules_import_and_define() {
    let body = "\
module m
  use, intrinsic :: iso, only: dp => real64
  use other
  interface
    subroutine declared(a)
      real a
    end subroutine
  end interface
  real, dimension(3) :: tab = 0
contains
  pure function area(p) result(r)
    type(point), intent(in) :: p(:)
    r = p(1)%x + &
        norm(p(ix(3))%y) + tab(2)
    select case (kind_of(r))
    case (1); call p(1)%move(dx=r)
    case default; where (tab > r) tab = 0
    end select
  end function area
end module m
";
    let record = flows("m.f90", body);
    holds(&record, &[
        r#""line":2,"module":"iso","name":"real64","alias":"dp""#,
        r#""line":3,"module":"other","name":"","alias":"other""#,
        r#""name":"area","owner":"","file":"m.f90","line":11,"end_line":19"#,
        r#"["a",13,["r"],["m",[["n","p.x"],["c",0,0,[["m",[["n","p.y"],["c",1,0,[0]]]]]],["n","tab"]]],0]"#,
        r#"["x",15,["c",2,0,[["n","r"]]]],["b"],["x",16,["c",3,["n","p"],[["k","dx",["n","r"]]]]],["e"],["f"]"#,
        r#"["x",17,["m",[["n","tab"],["n","r"]]]],["b"],["a",17,["tab"],0,0],["j"],["j"]"#,
    ]);
    assert!(!record.contains("declared"), "{record}");
}

#[test]
fn a_word_is_a_keyword_only_where_a_statement_reads_it_as_one() {
    let record = flows("k.f90", "subroutine k(if, call)\nif = call\ncall(1) = if\nend\n");
    holds(&record, &[r#"[["a",2,["if"],["n","call"],0],["a",3,["call"],["n","if"],1]]"#, r#""calls":[]"#]);
}

#[test]
fn loops_that_share_a_label_join_together() {
    let body = "      SUBROUTINE L\n      DO 10 I = 1, 2\n      DO 10 J = 1, 2\n   10 S = I\n      T = S\n      END\n";
    holds(&flows("l.f", body), &[r#"["a",4,["s"],["n","i"],0],["j"],["j"],["a",5,["t"],["n","s"],0]]"#]);
}

/// A Fortran procedure outside a module is global: `CALL` names it with no
/// import, and it is most often in a file of its own.
#[test]
fn a_call_reaches_a_procedure_in_another_file() {
    let dir = std::env::temp_dir().join(format!("rg-fortran-{}-files", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a temporary directory");
    for (file, body) in [("a.f", "      SUBROUTINE A\n      CALL B\n      END\n"), ("b.f", "      SUBROUTINE B\n      END\n")] {
        std::fs::write(dir.join(file), body).expect("the sample is written");
    }
    let out = Command::new(env!("CARGO_BIN_EXE_rust-graph"))
        .args(["build", dir.to_str().expect("a UTF-8 path"), "--no-cache", "--stdout"])
        .output()
        .expect("the binary runs");
    std::fs::remove_dir_all(&dir).expect("the directory is removed");
    holds(&String::from_utf8(out.stdout).expect("UTF-8 output"), &[r#"{"caller":"a.f:a","callee":"b.f:b","line":2"#]);
}

#[test]
fn modules_and_programs_emit_named_module_symbols() {
    let mod_body = "\
module constants
  implicit none
  interface generic_op
    module procedure impl_op
  end interface
  integer, parameter :: dp = 8
contains
  subroutine helper(x)
    integer x
    x = dp
  end subroutine helper
end module constants
";
    let record = flows("constants.f90", mod_body);
    holds(&record, &[
        r#""id":"constants.f90:constants","name":"constants","owner":"","file":"constants.f90","line":1,"end_line":12,"kind":"module","lang":"F90","params":[]"#,
        r#""id":"constants.f90:helper","name":"helper","owner":"","file":"constants.f90","line":8,"end_line":11,"kind":"function","lang":"F90","params":["x"]"#,
    ]);
    assert!(!record.contains("impl_op"), "{record}");

    let prog_body = "\
program main
  implicit none
  call helper()
end program main
";
    let prog_record = flows("main.f90", prog_body);
    holds(&prog_record, &[
        r#""id":"main.f90:main","name":"main","owner":"","file":"main.f90","line":1,"end_line":4,"kind":"module","lang":"F90","params":[]"#,
    ]);
}

#[test]
fn statement_functions_emit_symbols_and_resolve_calls() {
    let body = "\
      SUBROUTINE WORK( N, A, X, Y )
      INTEGER N, I
      REAL A( N ), X, Y
      REAL CABS1, SCALE2
      CABS1( ZDUM ) = ABS( REAL( ZDUM ) ) + ABS( AIMAG( ZDUM ) )
      SCALE2( U, V ) = CABS1( U ) + V
      Y = SCALE2( X, 1.0 )
      A( I ) = Y
      END
";
    let record = flows("stmtfn.f", body);
    holds(&record, &[
        r#""id":"stmtfn.f:work","name":"work","owner":"","file":"stmtfn.f","line":1,"end_line":9,"kind":"function","lang":"F90","params":["n","a","x","y"]"#,
        r#""id":"stmtfn.f:cabs1","name":"cabs1","owner":"","file":"stmtfn.f","line":5,"end_line":5,"kind":"function","lang":"F90","params":["zdum"]"#,
        r#""id":"stmtfn.f:scale2","name":"scale2","owner":"","file":"stmtfn.f","line":6,"end_line":6,"kind":"function","lang":"F90","params":["u","v"]"#,
        r#"["r",5,["m",[["c",0,0,[["c",1,0,[["n","zdum"]]]]],["c",2,0,[["c",3,0,[["n","zdum"]]]]]]]]"#,
        r#"["r",6,["m",[["c",0,0,[["n","u"]]],["n","v"]]]]"#,
        r#"["a",7,["y"],["c",0,0,[["n","x"],0]],0],["a",8,["a"],["n","y"],1]"#,
    ]);
    // Array element assignment `A( I ) = Y` must not become a function symbol.
    assert!(!record.contains(r#""id":"stmtfn.f:a""#), "{record}");

    // Verify calls to statement functions resolve as same-file EXTRACTED edges.
    let dir = std::env::temp_dir().join(format!("rg-fortran-{}-stmtfn-edge", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a temporary directory");
    std::fs::write(dir.join("stmtfn.f"), body).expect("the sample is written");
    let out = Command::new(env!("CARGO_BIN_EXE_rust-graph"))
        .args(["build", dir.to_str().expect("a UTF-8 path"), "--no-cache", "--stdout"])
        .output()
        .expect("the binary runs");
    std::fs::remove_dir_all(&dir).expect("the directory is removed");
    let graph = String::from_utf8(out.stdout).expect("UTF-8 output");
    holds(&graph, &[
        r#"{"caller":"stmtfn.f:scale2","callee":"stmtfn.f:cabs1","line":6"#,
        r#"{"caller":"stmtfn.f:work","callee":"stmtfn.f:scale2","line":7"#,
    ]);
}

#[test]
fn empty_event_named_module_is_emitted() {
    let body = "\
module la_xisnan
  interface la_isnan
    module procedure sisnan
  end interface
contains
  logical function sisnan(x)
    real :: x
    sisnan = (x /= x)
  end function sisnan
end module la_xisnan
";
    let record = flows("la_xisnan.f90", body);
    holds(&record, &[
        r#""id":"la_xisnan.f90:la_xisnan","name":"la_xisnan","owner":"","file":"la_xisnan.f90","line":1,"end_line":10,"kind":"module","lang":"F90","params":[]"#,
        r#""id":"la_xisnan.f90:sisnan","name":"sisnan","owner":"","file":"la_xisnan.f90","line":6,"end_line":9,"kind":"function","lang":"F90","params":["x"]"#,
    ]);
}
