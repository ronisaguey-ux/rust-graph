//! COBOL facts: what the line reader and the CST write for the same source,
//! and that the audit finds nothing the CST lost.
//!
//! Run with `cargo test --features "deep parser" --test facts_cobol`.
#![cfg(all(feature = "deep", feature = "parser"))]

use std::process::Command;

/// The rows of the graph of `files`, read by `reader`. The default reader
/// compares both and falls back to the lines if the tree lost a fact.
fn build(name: &str, files: &[(&str, &str)], reader: Option<&str>) -> String {
    let folder = format!("rg-cobol-{}-{name}{}", std::process::id(), reader.unwrap_or("--both"));
    let dir = std::env::temp_dir().join(folder);
    std::fs::create_dir_all(&dir).expect("a temporary directory");
    for (file, body) in files {
        std::fs::write(dir.join(file), body).expect("the sample is written");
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
    all(name, &[("a.cbl", body)], facts, absent);
}

/// `statements` as the first paragraph of a program.
fn program(statements: &str) -> String {
    let lines: String = statements.lines().map(|line| format!("           {line}\n")).collect();
    let head = "       PROGRAM-ID. P.\n       PROCEDURE DIVISION.\n       MAIN.\n";
    format!("{head}{lines}       LAST-ONE.\n           EXIT.\n")
}

#[test]
fn a_program_owns_its_sections_and_paragraphs() {
    let body = r##"       IDENTIFICATION DIVISION.
       PROGRAM-ID. OUTER.
       AUTHOR. SOMEONE (NOT A CALL).
       DATA DIVISION.
       WORKING-STORAGE SECTION.
       01  W-A             PIC X(8) VALUE 'INNER'.
       01  W-B             PIC S9(4)V9(2) COMP VALUE 1.
       01  W-C REDEFINES W-B PIC -(9)9.99.
       PROCEDURE DIVISION USING L-A BY VALUE L-B RETURNING L-R.
       FIRST-PART SECTION.
           PERFORM STEP-1 THRU STEP-2.
           CALL W-A USING W-B.
       STEP-1.
           GO TO STEP-1 STEP-2 DEPENDING ON W-B.
       STEP-2. EXIT.
       IDENTIFICATION DIVISION.
       PROGRAM-ID. INNER.
       PROCEDURE DIVISION USING I-A.
           MOVE 1 TO I-A.
       END PROGRAM INNER.
       END PROGRAM OUTER.
"##;
    let facts = [
        r#""name":"outer","owner":"","file":"a.cbl","line":2,"end_line":21,"kind":"function","lang":"COBOL","params":["l-a","l-b"]"#,
        r#""name":"first-part","owner":"outer","file":"a.cbl","line":10,"end_line":15"#,
        r#""name":"step-1","owner":"outer","file":"a.cbl","line":13,"end_line":14"#,
        r#""name":"inner","owner":"","file":"a.cbl","line":17,"end_line":20"#,
        r#"["a",8,["w-c"],["n","w-b"],0]"#,
        r#"["r",9,["n","l-r"]]"#,
        r#"["step-1",11,"a.cbl:outer.step-1",null,0],["step-2",11,"a.cbl:outer.step-2",null,0],["inner",12,"a.cbl:inner",null,0]"#,
        r#"["x",14,["n","w-b"]],["x",14,["c",0,0,[]]],["x",14,["c",1,0,[]]]"#,
    ];
    both("program", body, &facts, &[r#"["x",0"#, r#"["s9""#, r#""name":"author""#, r#"["not""#]);
}

#[test]
fn a_statement_writes_what_its_words_say() {
    let body = program(
        "MOVE A OF B TO C D(I).
ADD A B TO C.
ADD A TO B GIVING C.
DIVIDE A INTO B GIVING C REMAINDER D.
COMPUTE C ROUNDED = (A + 1) * FUNCTION MAX(B, D).
STRING A DELIMITED BY SIZE 'X' INTO C POINTER D.
UNSTRING A DELIMITED BY ',' INTO B C.
INSPECT A TALLYING B FOR ALL 'X'.
INSPECT A REPLACING ALL B BY C.
READ F INTO A.
WRITE R FROM A.
ACCEPT A FROM DATE.
SET I UP BY 1.
DISPLAY 'IF (A)' A UPON CONSOLE.
CALL 'SUB' USING BY CONTENT A RETURNING B.
SORT F ON ASCENDING KEY K USING G OUTPUT PROCEDURE LAST-ONE.
MOVE A(1:N) TO B(2:3).
GOBACK.",
    );
    let facts = [
        r#"["a",4,["c","d"],["n","b.a"],1],["a",5,["c"],["m",[["n","a"],["n","b"]]],1],["a",6,["c"],["m",[["n","a"],["n","b"]]],0],["a",7,["c","d"],["m",[["n","a"],["n","b"]]],0]"#,
        r#"["a",8,["c"],["m",[["n","a"],["c",0,0,[["n","b"],["n","d"]]]]],0],["a",9,["c","d"],["n","a"],1],["a",10,["b","c"],["n","a"],0]"#,
        r#"["a",11,["b"],["n","a"],1],["a",12,["a"],["m",[["n","b"],["n","c"]]],1],["a",13,["a"],["n","f"],0],["a",14,["r"],["n","a"],0],["x",14,["n","r"]]"#,
        r#"["a",15,["a"],0,0],["a",16,["i"],0,1],["x",17,["n","a"]],["a",18,["b"],["c",1,0,[["n","a"]]],0]"#,
        r#"["a",19,["f"],["n","g"],0],["x",19,["c",2,0,[]]],["a",20,["b"],["n","a"],1],["r",21,0]"#,
    ];
    both("statements", &body, &facts, &[r#"["if""#, "console"]);
}

#[test]
fn a_phrase_a_condition_and_a_loop_open_blocks() {
    let body = program(
        "READ F AT END MOVE 1 TO A NOT END PERFORM LAST-ONE END-READ
IF A = 1 AND B MOVE A TO C ELSE MOVE B TO C.
EVALUATE A WHEN 1 WHEN B MOVE C TO D
  WHEN OTHER MOVE D TO C END-EVALUATE
SEARCH T AT END MOVE 1 TO A WHEN T-K(I) = B MOVE B TO D.
PERFORM LAST-ONE 3 TIMES
PERFORM VARYING I FROM J BY 1 UNTIL I > N
  MOVE I TO A
END-PERFORM.",
    );
    let facts = [
        r#"["x",4,["n","f"]],["b"],["a",4,["a"],0,0],["e"],["f"],["x",4,["c",0,0,[]]],["j"]"#,
        r#"["x",5,["m",[["n","a"],["n","b"]]]],["b"],["a",5,["c"],["n","a"],0],["e"],["f"],["a",5,["c"],["n","b"],0],["j"]"#,
        r#"["x",6,["n","a"]],["x",6,["n","b"]],["b"],["a",6,["d"],["n","c"],0],["e"],["f"],["a",7,["c"],["n","d"],0],["j"]"#,
        r#"["x",8,["n","t"]],["x",8,["m",[["n","t-k"],["n","b"]]]],["b"],["a",8,["d"],["n","b"],0],["e"],["f"],["a",8,["a"],0,0],["j"]"#,
        r#"["b"],["x",9,["c",1,0,[]]],["j"]"#,
        r#"["a",10,["i"],["n","j"],0],["x",10,["m",[["n","i"],["n","n"]]]],["b"],["a",11,["a"],["n","i"],0],["a",10,["i"],0,1],["j"]"#,
    ];
    both("blocks", &body, &facts, &[r#"["end-read""#, r#"["search""#]);
}

#[test]
fn a_command_of_another_language_names_what_it_reads_and_writes() {
    let body = program(
        "EXEC SQL
  SELECT X.NAME, MAX(AGE) INTO :H-A, :H-G.H-B:H-I -- comment
    FROM X WHERE ID = :H-C
END-EXEC
EXEC SQL UPDATE X SET NAME = :H-A WHERE ID = :H-C END-EXEC
EXEC SQL WHENEVER SQLERROR GO TO LAST-ONE END-EXEC
EXEC CICS READ INTO(H-A) RIDFLD(H-C) RESP(H-R) END-EXEC
EXEC CICS LINK PROGRAM('OTHER') COMMAREA(H-A) END-EXEC
EXEC CICS RETURN TRANSID(H-T) END-EXEC.",
    );
    let facts = [
        r#"["a",4,["h-a","h-g.h-b","h-i"],["n","h-c"],0],["x",8,["m",[["n","h-a"],["n","h-c"]]]],["x",9,["c",0,0,[]]]"#,
        r#"["a",10,["h-a"],["n","h-c"],0],["a",10,["h-r"],0,0],["x",11,["c",1,0,[["n","h-a"]]]],["r",12,["n","h-t"]]"#,
        r#"["last-one",9,"a.cbl:p.last-one",null,0],["other",11,null,null,0]"#,
    ];
    both("commands", &body, &facts, &[r#"["max""#, r#""x.name""#, r#"["into""#]);
}

#[test]
fn an_unclosed_quote_in_sql_does_not_break_the_statements_after_it() {
    let body = program("EXEC SQL\n  SELECT REPLACE('sometext, ',', '.')\nEND-EXEC.\nMOVE 1 TO A.");
    let facts = [
        r#""name":"p""#,
        r#""name":"last-one""#,
        r#"["a",7,["a"],0,0]"#,
    ];
    both("sql-quote", &body, &facts, &[]);
}

#[test]
fn columns_and_continued_lines_are_no_code() {
    let text = format!("{:<72}", "000400     MOVE \"A TEXT (NOT A CALL)");
    let body = format!(
        "000100 PROGRAM-ID. CARDS.                                               LABEL001
000200 PROCEDURE DIVISION.                                              LABEL002
000300 MAIN.                                                            LABEL003
{text}LABEL004
000500-    \" GOES ON\" TO OUT-TE                                         LABEL005
000600-    XT.                                                          LABEL006
000700*    PERFORM NOTHING.                                             LABEL007
000800     PERFORM LAST-ONE.                                            LABEL008
000900 LAST-ONE.                                                        LABEL009
001000     MOVE OUT-TEXT TO B.                                          LABEL010
"
    );
    let facts = [
        r#"["a",4,["out-text"],0,0],["x",8,["c",0,0,[]]]"#,
        r#"["last-one",8,"a.cbl:cards.last-one",null,0]"#,
        r#"["a",10,["b"],["n","out-text"],0]"#,
    ];
    both("columns", &body, &facts, &["label", "nothing", r#"["not""#]);
}

#[test]
fn a_copybook_and_a_program_are_found_in_other_files() {
    let files = [
        ("main.cbl", "identification division.\nprogram-id. main.\ndata division.\nworking-storage section.\ncopy book-a replacing ==:x:== by ==y==.\nprocedure division.\n    call 'WORKER' using a.\n    perform from-book.\n    copy 'Book-B.cpy'.\n"),
        ("BOOK-A.cpy", "       01  :X:-REC PIC X(3).\n"),
        ("Book-B.cpy", "       FROM-BOOK.\n           MOVE 1 TO A.\n"),
        ("worker.cbl", "       PROGRAM-ID. Worker.\n       PROCEDURE DIVISION USING L-A.\n           MOVE 1 TO L-A.\n"),
    ];
    let facts = [
        r#""line":5,"module":"book-a","name":"","alias":"","star":true,"target":"BOOK-A.cpy""#,
        r#""line":9,"module":"Book-B.cpy","name":"","alias":"","star":true,"target":"Book-B.cpy""#,
        r#"["worker",7,"worker.cbl:worker",null,0],["from-book",8,"Book-B.cpy:from-book",null,0]"#,
    ];
    all("copy", &files, &facts, &[r#""module":"y""#]);
}

#[test]
fn data_division_hierarchy_and_condition_names() {
    let body = r##"       IDENTIFICATION DIVISION.
       PROGRAM-ID. HIER.
       DATA DIVISION.
       WORKING-STORAGE SECTION.
       01  WS-REC.
           05  WS-GROUP.
               10  WS-LEAF PIC X(4).
           05  FILLER.
               10  WS-UNDER-FILLER PIC X(4).
           05  WS-FLAG PIC X.
               88  IS-YES VALUE 'Y'.
               88  IS-NO  VALUE 'N'.
           05  WS-CALLEE PIC X(8) VALUE 'HELPER'.
       77  WS-CODE PIC 9.
           88  CODE-OK VALUE 0.
       PROCEDURE DIVISION.
       MAIN.
           MOVE 'A' TO WS-REC.
           CALL WS-CALLEE USING WS-LEAF.
           IF IS-YES AND CODE-OK
               DISPLAY WS-UNDER-FILLER
           END-IF.
           STOP RUN.
"##;
    let facts = [
        r#"["a",6,["ws-group"],["n","ws-rec"],0]"#,
        r#"["a",7,["ws-leaf"],["n","ws-group"],0]"#,
        r#"["a",9,["ws-under-filler"],["n","ws-rec"],0]"#,
        r#"["a",10,["ws-flag"],["n","ws-rec"],0]"#,
        r#"["a",11,["is-yes"],["n","ws-flag"],0]"#,
        r#"["a",12,["is-no"],["n","ws-flag"],0]"#,
        r#"["a",13,["ws-callee"],["n","ws-rec"],0]"#,
        r#"["a",15,["code-ok"],["n","ws-code"],0]"#,
        r#"["helper",19,null,null,0]"#,
    ];
    both("hierarchy", body, &facts, &[r#"["a",8,"#, r#"["a",14,"#]);
}

#[test]
fn a_move_to_a_group_reaches_its_fields() {
    let body = r##"       IDENTIFICATION DIVISION.
       PROGRAM-ID. GROUPS.
       DATA DIVISION.
       WORKING-STORAGE SECTION.
       01  WS-REC.
           05  WS-GROUP.
               10  WS-LEAF PIC X(4).
           05  FILLER.
               10  WS-FILLER-LEAF PIC X(4).
           05  WS-FLAG PIC X.
               88  IS-YES VALUE 'Y'.
       01  WS-SRC  PIC X(4).
       01  WS-OUT  PIC X(4).
       PROCEDURE DIVISION.
       MAIN.
           MOVE WS-SRC TO WS-REC.
           MOVE WS-GROUP TO WS-OUT.
           STOP RUN.
"##;
    let facts = [
        r#"["a",16,["ws-rec","ws-group","ws-leaf","ws-filler-leaf","ws-flag"],["n","ws-src"],0]"#,
        r#"["a",17,["ws-out"],["n","ws-group"],0]"#,
    ];
    both("group-move", body, &facts, &[r#"["a",16,["ws-rec"],"#]);
}

#[test]
fn file_section_select_status_and_write_link() {
    let body = r##"       IDENTIFICATION DIVISION.
       PROGRAM-ID. FILES.
       ENVIRONMENT DIVISION.
       INPUT-OUTPUT SECTION.
       FILE-CONTROL.
           SELECT OUT-FILE ASSIGN TO 'out.dat'
               FILE STATUS IS WS-STAT.
       DATA DIVISION.
       FILE SECTION.
       FD  OUT-FILE.
       01  OUT-REC.
           05  OUT-NAME PIC X(20).
       WORKING-STORAGE SECTION.
       01  WS-STAT PIC XX.
       01  WS-IN   PIC X(20).
       PROCEDURE DIVISION.
       MAIN.
           WRITE OUT-REC FROM WS-IN.
           WRITE OUT-REC.
           STOP RUN.
"##;
    let facts = [
        r#"["a",6,["ws-stat"],["n","out-file"],0]"#,
        r#"["a",11,["out-rec"],["n","out-file"],0]"#,
        r#"["a",12,["out-name"],["n","out-rec"],0]"#,
        r#"["a",18,["out-rec","out-name"],["n","ws-in"],0]"#,
        r#"["a",18,["out-file"],["n","out-rec"],0]"#,
        r#"["a",19,["out-file"],["n","out-rec"],0]"#,
    ];
    both("files", body, &facts, &[r#"["a",14,"#, r#"["a",15,"#]);
}

#[test]
fn perform_thru_calls_intermediate_paragraphs() {
    let body = r##"       IDENTIFICATION DIVISION.
       PROGRAM-ID. THRUPROG.
       PROCEDURE DIVISION.
       MAIN.
           PERFORM STEP-1 THRU STEP-3.
           STOP RUN.
       STEP-1.
           MOVE 1 TO A.
       STEP-2.
           MOVE 2 TO B.
       STEP-3.
           EXIT.
"##;
    let facts = [
        r#"["step-1",5,"a.cbl:thruprog.step-1",null,0]"#,
        r#"["step-2",5,"a.cbl:thruprog.step-2",null,0]"#,
        r#"["step-3",5,"a.cbl:thruprog.step-3",null,0]"#,
    ];
    both("thru", body, &facts, &[]);
}

#[test]
fn acucobol_terminal_debug_lines_parse_without_fallback() {
    let body = "* Sample ACU terminal format.\n\
IDENTIFICATION DIVISION.\n\
PROGRAM-ID. ACUDBG.\n\
PROCEDURE DIVISION.\n\
      DISPLAY 'OK'\n\
      END-DISPLAY.\n\
\\D    DISPLAY 'DBG'\n\
\\D    END-DISPLAY.\n\
      STOP RUN.\n";
    let facts = [
        r#""name":"acudbg","owner":"","file":"a.cbl""#,
        r#"["r",9,0]"#,
    ];
    both("acudbg", body, &facts, &[]);
}

#[test]
fn read_and_return_populate_fd_and_sd_records() {
    let body = r##"       IDENTIFICATION DIVISION.
       PROGRAM-ID. READFD.
       DATA DIVISION.
       FILE SECTION.
       FD  IN-FILE.
       01  IN-REC.
           05  IN-NAME PIC X(20).
       01  IN-ALT PIC X(20).
       SD  SORT-FILE.
       01  SORT-REC.
           05  SORT-KEY PIC X(8).
       WORKING-STORAGE SECTION.
       01  WS-DEST PIC X(20).
       01  WS-KEY  PIC X(8).
       PROCEDURE DIVISION.
       MAIN.
           READ IN-FILE.
           READ IN-FILE INTO WS-DEST.
           READ IN-FILE KEY IS WS-KEY.
           RETURN SORT-FILE.
           STOP RUN.
"##;
    let facts = [
        r#"["a",17,["in-rec","in-name","in-alt"],["n","in-file"],0]"#,
        r#"["a",18,["in-rec","in-name","in-alt","ws-dest"],["n","in-file"],0]"#,
        r#"["a",19,["in-rec","in-name","in-alt"],["m",[["n","in-file"],["n","ws-key"]]],0]"#,
        r#"["a",20,["sort-rec","sort-key"],["n","sort-file"],0]"#,
    ];
    both("read-fd", body, &facts, &[r#"["x",17,"#, r#"["x",20,"#]);
}

#[test]
fn call_using_tracks_by_reference_mutations() {
    let body = program(
        "CALL 'SUB' USING A BY CONTENT B BY VALUE C BY REFERENCE D.
CALL 'SUB2' USING LENGTH OF E F RETURNING R.",
    );
    let facts = [
        r#"["a",4,["a","d"],["c",0,0,[["n","a"],["n","b"],["n","c"],["n","d"]]],1]"#,
        r#"["a",5,["r"],["c",1,0,[["n","e"],["n","f"]]],0]"#,
        r#"["a",5,["f"],0,1]"#,
    ];
    both("call-by-ref", &body, &facts, &[r#"["a",4,["a","b""#, r#"["a",5,["e""#]);
}

#[test]
fn continued_decimal_number_parses_without_recovery() {
    let body = "000100 IDENTIFICATION DIVISION.                                         NC01
000200 PROGRAM-ID. NUMCONT.                                             NC02
000300 PROCEDURE DIVISION.                                              NC03
000400 MAIN.                                                            NC04
000500     MOVE 99                                                      NC05
000600-         .                                                       NC06
000700-         75 TO CONT-B.                                           NC07
000800     STOP RUN.                                                    NC08
";
    let facts = [
        r#""recoveries":0"#,
        r#"["a",5,["cont-b"],0,0]"#,
    ];
    both("num-cont", body, &facts, &[]);
}
