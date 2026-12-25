//! The words of COBOL that are no names.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    /// Starts a statement of the procedure division.
    Verb,
    /// `ZERO`: a value.
    Constant,
    /// Says something in one place and is a name in all others.
    Soft,
    Plain,
}

/// The word `text` is, if it is one: in capitals, and what it is.
pub fn known(text: &[u8]) -> Option<(&'static str, Group)> {
    let mut upper = [0; 24];
    let upper = upper.get_mut(..text.len())?;
    upper.copy_from_slice(text);
    upper.make_ascii_uppercase();
    let of = |words: &'static [&'static str]| words.binary_search_by(|word| word.as_bytes().cmp(upper)).ok().map(|at| words[at]);
    let groups = [(PLAIN, Group::Plain), (VERBS, Group::Verb), (CONSTANTS, Group::Constant), (SOFT, Group::Soft)];
    groups.into_iter().find_map(|(words, group)| Some((of(words)?, group)))
}

const VERBS: &[&str] = &[
    "ACCEPT", "ADD", "ALTER", "CALL", "CANCEL", "CLOSE", "COMPUTE", "CONTINUE", "DELETE", "DISABLE", "DISPLAY", "DIVIDE",
    "ENABLE", "ENTRY", "EVALUATE", "EXAMINE", "EXEC", "EXECUTE", "EXHIBIT", "EXIT", "GENERATE", "GO", "GOBACK", "IF",
    "INITIALIZE", "INITIATE", "INSPECT", "INVOKE", "MERGE", "MOVE", "MULTIPLY", "OPEN", "PERFORM", "PURGE", "READ", "RECEIVE",
    "RELEASE", "RETURN", "REWRITE", "SEARCH", "SEND", "SET", "SORT", "START", "STOP", "STRING", "SUBTRACT", "SUPPRESS",
    "TERMINATE", "TRANSFORM", "UNLOCK", "UNSTRING", "USE", "WRITE",
];

const CONSTANTS: &[&str] = &[
    "ALL", "FALSE", "HIGH-VALUE", "HIGH-VALUES", "LOW-VALUE", "LOW-VALUES", "NULL", "NULLS", "QUOTE", "QUOTES", "SPACE",
    "SPACES", "TRUE", "ZERO", "ZEROES", "ZEROS",
];

const SOFT: &[&str] = &[
    "AUTHOR", "CD", "CICS", "CLASS-ID", "COMMIT", "DATE-COMPILED", "DATE-WRITTEN", "DECLARATIVES", "DLI", "EOP", "ESCAPE",
    "FACTORY", "FD", "FILE-CONTROL", "FINISH", "FOREVER", "FUNCTION-ID", "I-O-CONTROL", "INSTALLATION", "INTERFACE-ID", "JSON",
    "METHOD-ID", "OBJECT", "OBJECT-COMPUTER", "PARSE", "PROGRAM-ID", "RD", "REMARKS", "REPOSITORY", "ROLLBACK", "SD",
    "SECURITY", "SOURCE-COMPUTER", "SPECIAL-NAMES", "SQL", "SQLIMS", "XML",
];

const PLAIN: &[&str] = &[
    "ACCESS", "ADDRESS", "ADVANCING", "AFTER", "ALPHABET", "ALPHABETIC", "ALPHABETIC-LOWER", "ALPHABETIC-UPPER", "ALPHANUMERIC",
    "ALPHANUMERIC-EDITED", "ALSO", "ALTERNATE", "AND", "ANY", "ARE", "AREA", "AREAS", "ASCENDING", "ASSIGN", "AT", "BEFORE",
    "BEGINNING", "BINARY", "BLANK", "BLOCK", "BOTTOM", "BY", "BYTES", "CHARACTER", "CHARACTERS", "CODE", "CODE-SET",
    "COLLATING", "COLUMN", "COMMA", "COMMON", "COMMUNICATION", "COMP", "COMP-1", "COMP-2", "COMP-3", "COMP-4", "COMP-5",
    "COMP-X", "COMPUTATIONAL", "COMPUTATIONAL-1", "COMPUTATIONAL-2", "COMPUTATIONAL-3", "COMPUTATIONAL-4", "COMPUTATIONAL-5",
    "COMPUTATIONAL-X", "CONFIGURATION", "CONTAINS", "CONTENT", "CONTROL", "CONTROLS", "CONVERTING", "COPY", "CORR",
    "CORRESPONDING", "COUNT", "CURRENCY", "DATA", "DATE", "DAY", "DAY-OF-WEEK", "DBCS", "DEBUGGING", "DECIMAL-POINT",
    "DELIMITED", "DELIMITER", "DEPENDING", "DESCENDING", "DESTINATION", "DETAIL", "DIVISION", "DOWN", "DUPLICATES", "DYNAMIC",
    "EGCS", "ELSE", "EMI", "END", "END-ACCEPT", "END-ADD", "END-CALL", "END-COMPUTE", "END-DELETE", "END-DISPLAY", "END-DIVIDE",
    "END-EVALUATE", "END-EXEC", "END-IF", "END-INVOKE", "END-JSON", "END-MULTIPLY", "END-OF-PAGE", "END-PERFORM", "END-READ",
    "END-RECEIVE", "END-RETURN", "END-REWRITE", "END-SEARCH", "END-START", "END-STRING", "END-SUBTRACT", "END-UNSTRING",
    "END-WRITE", "END-XML", "ENDING", "ENTER", "ENVIRONMENT", "EQUAL", "ERROR", "ESI", "EVERY", "EXCEPTION", "EXTEND",
    "EXTERNAL", "FILE", "FILLER", "FINAL", "FIRST", "FOOTING", "FOR", "FROM", "FUNCTION", "FUNCTION-POINTER", "GIVING",
    "GLOBAL", "GREATER", "GROUP", "GROUP-USAGE", "HEADING", "I-O", "IDENTIFICATION", "IN", "INDEX", "INDEXED", "INDICATE",
    "INITIAL", "INPUT", "INPUT-OUTPUT", "INTO", "INVALID", "IS", "JUST", "JUSTIFIED", "KANJI", "KEY", "LABEL", "LAST",
    "LEADING", "LEFT", "LENGTH", "LESS", "LIMIT", "LIMITS", "LINAGE", "LINE", "LINES", "LINKAGE", "LOCAL-STORAGE", "LOCK",
    "MEMORY", "MESSAGE", "MODE", "MODULES", "MULTIPLE", "NATIONAL", "NATIONAL-EDITED", "NATIVE", "NEGATIVE", "NEXT", "NO",
    "NOT", "NUMBER", "NUMERIC", "NUMERIC-EDITED", "OBJECT-REFERENCE", "OCCURS", "OF", "OFF", "OMITTED", "ON", "OPTIONAL", "OR",
    "ORDER", "ORGANIZATION", "OTHER", "OUTPUT", "OVERFLOW", "PACKED-DECIMAL", "PADDING", "PAGE", "PF", "PH", "PIC", "PICTURE",
    "PLUS", "POINTER", "POSITION", "POSITIVE", "PRINTING", "PROCEDURE", "PROCEDURE-POINTER", "PROCEDURES", "PROCEED",
    "PROCESSING", "PROGRAM", "QUEUE", "RANDOM", "RECORD", "RECORDING", "RECORDS", "RECURSIVE", "REDEFINES", "REEL", "REFERENCE",
    "REFERENCES", "RELATIVE", "RELOAD", "REMAINDER", "REMOVAL", "RENAMES", "REPLACE", "REPLACING", "REPORT", "REPORTING",
    "REPORTS", "RERUN", "RESERVE", "RESET", "RETURNING", "REVERSED", "REWIND", "RF", "RH", "RIGHT", "ROUNDED", "RUN", "SAME",
    "SCREEN", "SECTION", "SEGMENT", "SEGMENT-LIMIT", "SELECT", "SENTENCE", "SEPARATE", "SEQUENCE", "SEQUENTIAL", "SIGN", "SIZE",
    "SORT-MERGE", "SOURCE", "STANDARD", "STANDARD-1", "STANDARD-2", "STATUS", "SUB-QUEUE-1", "SUB-QUEUE-2", "SUB-QUEUE-3",
    "SUM", "SYMBOLIC", "SYNC", "SYNCHRONIZED", "TABLE", "TALLYING", "TAPE", "TERMINAL", "TEST", "TEXT", "THAN", "THEN",
    "THROUGH", "THRU", "TIME", "TIMES", "TO", "TOP", "TRAILING", "TYPE", "UNIT", "UNTIL", "UP", "UPON", "USAGE", "USING",
    "VALUE", "VALUES", "VARYING", "WHEN", "WITH", "WORDS", "WORKING-STORAGE",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_word_is_found_in_any_case() {
        for words in [PLAIN, VERBS, CONSTANTS, SOFT] {
            assert!(words.is_sorted());
            assert!(words.iter().all(|word| known(word.to_ascii_lowercase().as_bytes()).is_some_and(|found| found.0 == *word)));
        }
        assert_eq!(known(b"Move"), Some(("MOVE", Group::Verb)));
        assert_eq!(known(b"MOVE-IT"), None);
    }
}
