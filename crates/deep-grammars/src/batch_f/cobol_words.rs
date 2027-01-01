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

/// First-letter bucket boundaries into `WORDS` (`A`..=`Z`).
const BUCKETS: [usize; 27] = {
    let mut bounds = [0usize; 27];
    let mut i = 0;
    let mut letter = 0usize;
    while letter < 26 {
        bounds[letter] = i;
        let target = b'A' + letter as u8;
        while i < WORDS.len() && WORDS[i].0.as_bytes()[0] == target {
            i += 1;
        }
        letter += 1;
    }
    bounds[26] = i;
    bounds
};

/// The word `text` is, if it is one: in capitals, and what it is.
pub fn known(text: &[u8]) -> Option<(&'static str, Group)> {
    let first = text.first()?.to_ascii_uppercase();
    if !first.is_ascii_uppercase() || text.len() > 19 {
        return None;
    }
    let mut upper = [0u8; 20];
    let upper = &mut upper[..text.len()];
    upper.copy_from_slice(text);
    upper.make_ascii_uppercase();
    let bucket = (first - b'A') as usize;
    let slice = &WORDS[BUCKETS[bucket]..BUCKETS[bucket + 1]];
    slice.binary_search_by(|(word, _)| word.as_bytes().cmp(upper)).ok().map(|at| slice[at])
}

const WORDS: &[(&str, Group)] = &[
    ("ACCEPT", Group::Verb), ("ACCESS", Group::Plain), ("ADD", Group::Verb), ("ADDRESS", Group::Plain),
    ("ADVANCING", Group::Plain), ("AFTER", Group::Plain), ("ALL", Group::Constant), ("ALPHABET", Group::Plain),
    ("ALPHABETIC", Group::Plain), ("ALPHABETIC-LOWER", Group::Plain), ("ALPHABETIC-UPPER", Group::Plain),
    ("ALPHANUMERIC", Group::Plain), ("ALPHANUMERIC-EDITED", Group::Plain), ("ALSO", Group::Plain),
    ("ALTER", Group::Verb), ("ALTERNATE", Group::Plain), ("AND", Group::Plain), ("ANY", Group::Plain),
    ("ARE", Group::Plain), ("AREA", Group::Plain), ("AREAS", Group::Plain), ("ASCENDING", Group::Plain),
    ("ASSIGN", Group::Plain), ("AT", Group::Plain), ("AUTHOR", Group::Soft), ("BEFORE", Group::Plain),
    ("BEGINNING", Group::Plain), ("BINARY", Group::Plain), ("BLANK", Group::Plain), ("BLOCK", Group::Plain),
    ("BOTTOM", Group::Plain), ("BY", Group::Plain), ("BYTES", Group::Plain), ("CALL", Group::Verb),
    ("CANCEL", Group::Verb), ("CD", Group::Soft), ("CHARACTER", Group::Plain), ("CHARACTERS", Group::Plain),
    ("CICS", Group::Soft), ("CLASS-ID", Group::Soft), ("CLOSE", Group::Verb), ("CODE", Group::Plain),
    ("CODE-SET", Group::Plain), ("COLLATING", Group::Plain), ("COLUMN", Group::Plain), ("COMMA", Group::Plain),
    ("COMMIT", Group::Soft), ("COMMON", Group::Plain), ("COMMUNICATION", Group::Plain), ("COMP", Group::Plain),
    ("COMP-1", Group::Plain), ("COMP-2", Group::Plain), ("COMP-3", Group::Plain), ("COMP-4", Group::Plain),
    ("COMP-5", Group::Plain), ("COMP-X", Group::Plain), ("COMPUTATIONAL", Group::Plain),
    ("COMPUTATIONAL-1", Group::Plain), ("COMPUTATIONAL-2", Group::Plain), ("COMPUTATIONAL-3", Group::Plain),
    ("COMPUTATIONAL-4", Group::Plain), ("COMPUTATIONAL-5", Group::Plain), ("COMPUTATIONAL-X", Group::Plain),
    ("COMPUTE", Group::Verb), ("CONFIGURATION", Group::Plain), ("CONTAINS", Group::Plain), ("CONTENT", Group::Plain),
    ("CONTINUE", Group::Verb), ("CONTROL", Group::Plain), ("CONTROLS", Group::Plain), ("CONVERTING", Group::Plain),
    ("COPY", Group::Plain), ("CORR", Group::Plain), ("CORRESPONDING", Group::Plain), ("COUNT", Group::Plain),
    ("CURRENCY", Group::Plain), ("DATA", Group::Plain), ("DATE", Group::Plain), ("DATE-COMPILED", Group::Soft),
    ("DATE-WRITTEN", Group::Soft), ("DAY", Group::Plain), ("DAY-OF-WEEK", Group::Plain), ("DBCS", Group::Plain),
    ("DEBUGGING", Group::Plain), ("DECIMAL-POINT", Group::Plain), ("DECLARATIVES", Group::Soft),
    ("DELETE", Group::Verb), ("DELIMITED", Group::Plain), ("DELIMITER", Group::Plain), ("DEPENDING", Group::Plain),
    ("DESCENDING", Group::Plain), ("DESTINATION", Group::Plain), ("DETAIL", Group::Plain), ("DISABLE", Group::Verb),
    ("DISPLAY", Group::Verb), ("DIVIDE", Group::Verb), ("DIVISION", Group::Plain), ("DLI", Group::Soft),
    ("DOWN", Group::Plain), ("DUPLICATES", Group::Plain), ("DYNAMIC", Group::Plain), ("EGCS", Group::Plain),
    ("ELSE", Group::Plain), ("EMI", Group::Plain), ("ENABLE", Group::Verb), ("END", Group::Plain),
    ("END-ACCEPT", Group::Plain), ("END-ADD", Group::Plain), ("END-CALL", Group::Plain), ("END-COMPUTE", Group::Plain),
    ("END-DELETE", Group::Plain), ("END-DISPLAY", Group::Plain), ("END-DIVIDE", Group::Plain),
    ("END-EVALUATE", Group::Plain), ("END-EXEC", Group::Plain), ("END-IF", Group::Plain), ("END-INVOKE", Group::Plain),
    ("END-JSON", Group::Plain), ("END-MULTIPLY", Group::Plain), ("END-OF-PAGE", Group::Plain),
    ("END-PERFORM", Group::Plain), ("END-READ", Group::Plain), ("END-RECEIVE", Group::Plain),
    ("END-RETURN", Group::Plain), ("END-REWRITE", Group::Plain), ("END-SEARCH", Group::Plain),
    ("END-START", Group::Plain), ("END-STRING", Group::Plain), ("END-SUBTRACT", Group::Plain),
    ("END-UNSTRING", Group::Plain), ("END-WRITE", Group::Plain), ("END-XML", Group::Plain), ("ENDING", Group::Plain),
    ("ENTER", Group::Plain), ("ENTRY", Group::Verb), ("ENVIRONMENT", Group::Plain), ("EOP", Group::Soft),
    ("EQUAL", Group::Plain), ("ERROR", Group::Plain), ("ESCAPE", Group::Soft), ("ESI", Group::Plain),
    ("EVALUATE", Group::Verb), ("EVERY", Group::Plain), ("EXAMINE", Group::Verb), ("EXCEPTION", Group::Plain),
    ("EXEC", Group::Verb), ("EXECUTE", Group::Verb), ("EXHIBIT", Group::Verb), ("EXIT", Group::Verb),
    ("EXTEND", Group::Plain), ("EXTERNAL", Group::Plain), ("FACTORY", Group::Soft), ("FALSE", Group::Constant),
    ("FD", Group::Soft), ("FILE", Group::Plain), ("FILE-CONTROL", Group::Soft), ("FILLER", Group::Plain),
    ("FINAL", Group::Plain), ("FINISH", Group::Soft), ("FIRST", Group::Plain), ("FOOTING", Group::Plain),
    ("FOR", Group::Plain), ("FOREVER", Group::Soft), ("FROM", Group::Plain), ("FUNCTION", Group::Plain),
    ("FUNCTION-ID", Group::Soft), ("FUNCTION-POINTER", Group::Plain), ("GENERATE", Group::Verb),
    ("GIVING", Group::Plain), ("GLOBAL", Group::Plain), ("GO", Group::Verb), ("GOBACK", Group::Verb),
    ("GREATER", Group::Plain), ("GROUP", Group::Plain), ("GROUP-USAGE", Group::Plain), ("HEADING", Group::Plain),
    ("HIGH-VALUE", Group::Constant), ("HIGH-VALUES", Group::Constant), ("I-O", Group::Plain),
    ("I-O-CONTROL", Group::Soft), ("IDENTIFICATION", Group::Plain), ("IF", Group::Verb), ("IN", Group::Plain),
    ("INDEX", Group::Plain), ("INDEXED", Group::Plain), ("INDICATE", Group::Plain), ("INITIAL", Group::Plain),
    ("INITIALIZE", Group::Verb), ("INITIATE", Group::Verb), ("INPUT", Group::Plain), ("INPUT-OUTPUT", Group::Plain),
    ("INSPECT", Group::Verb), ("INSTALLATION", Group::Soft), ("INTERFACE-ID", Group::Soft), ("INTO", Group::Plain),
    ("INVALID", Group::Plain), ("INVOKE", Group::Verb), ("IS", Group::Plain), ("JSON", Group::Soft),
    ("JUST", Group::Plain), ("JUSTIFIED", Group::Plain), ("KANJI", Group::Plain), ("KEY", Group::Plain),
    ("LABEL", Group::Plain), ("LAST", Group::Plain), ("LEADING", Group::Plain), ("LEFT", Group::Plain),
    ("LENGTH", Group::Plain), ("LESS", Group::Plain), ("LIMIT", Group::Plain), ("LIMITS", Group::Plain),
    ("LINAGE", Group::Plain), ("LINE", Group::Plain), ("LINES", Group::Plain), ("LINKAGE", Group::Plain),
    ("LOCAL-STORAGE", Group::Plain), ("LOCK", Group::Plain), ("LOW-VALUE", Group::Constant),
    ("LOW-VALUES", Group::Constant), ("MEMORY", Group::Plain), ("MERGE", Group::Verb), ("MESSAGE", Group::Plain),
    ("METHOD-ID", Group::Soft), ("MODE", Group::Plain), ("MODULES", Group::Plain), ("MOVE", Group::Verb),
    ("MULTIPLE", Group::Plain), ("MULTIPLY", Group::Verb), ("NATIONAL", Group::Plain),
    ("NATIONAL-EDITED", Group::Plain), ("NATIVE", Group::Plain), ("NEGATIVE", Group::Plain), ("NEXT", Group::Plain),
    ("NO", Group::Plain), ("NOT", Group::Plain), ("NULL", Group::Constant), ("NULLS", Group::Constant),
    ("NUMBER", Group::Plain), ("NUMERIC", Group::Plain), ("NUMERIC-EDITED", Group::Plain), ("OBJECT", Group::Soft),
    ("OBJECT-COMPUTER", Group::Soft), ("OBJECT-REFERENCE", Group::Plain), ("OCCURS", Group::Plain),
    ("OF", Group::Plain), ("OFF", Group::Plain), ("OMITTED", Group::Plain), ("ON", Group::Plain),
    ("OPEN", Group::Verb), ("OPTIONAL", Group::Plain), ("OR", Group::Plain), ("ORDER", Group::Plain),
    ("ORGANIZATION", Group::Plain), ("OTHER", Group::Plain), ("OUTPUT", Group::Plain), ("OVERFLOW", Group::Plain),
    ("PACKED-DECIMAL", Group::Plain), ("PADDING", Group::Plain), ("PAGE", Group::Plain), ("PARSE", Group::Soft),
    ("PERFORM", Group::Verb), ("PF", Group::Plain), ("PH", Group::Plain), ("PIC", Group::Plain),
    ("PICTURE", Group::Plain), ("PLUS", Group::Plain), ("POINTER", Group::Plain), ("POSITION", Group::Plain),
    ("POSITIVE", Group::Plain), ("PRINTING", Group::Plain), ("PROCEDURE", Group::Plain),
    ("PROCEDURE-POINTER", Group::Plain), ("PROCEDURES", Group::Plain), ("PROCEED", Group::Plain),
    ("PROCESSING", Group::Plain), ("PROGRAM", Group::Plain), ("PROGRAM-ID", Group::Soft), ("PURGE", Group::Verb),
    ("QUEUE", Group::Plain), ("QUOTE", Group::Constant), ("QUOTES", Group::Constant), ("RANDOM", Group::Plain),
    ("RD", Group::Soft), ("READ", Group::Verb), ("RECEIVE", Group::Verb), ("RECORD", Group::Plain),
    ("RECORDING", Group::Plain), ("RECORDS", Group::Plain), ("RECURSIVE", Group::Plain), ("REDEFINES", Group::Plain),
    ("REEL", Group::Plain), ("REFERENCE", Group::Plain), ("REFERENCES", Group::Plain), ("RELATIVE", Group::Plain),
    ("RELEASE", Group::Verb), ("RELOAD", Group::Plain), ("REMAINDER", Group::Plain), ("REMARKS", Group::Soft),
    ("REMOVAL", Group::Plain), ("RENAMES", Group::Plain), ("REPLACE", Group::Plain), ("REPLACING", Group::Plain),
    ("REPORT", Group::Plain), ("REPORTING", Group::Plain), ("REPORTS", Group::Plain), ("REPOSITORY", Group::Soft),
    ("RERUN", Group::Plain), ("RESERVE", Group::Plain), ("RESET", Group::Plain), ("RETURN", Group::Verb),
    ("RETURNING", Group::Plain), ("REVERSED", Group::Plain), ("REWIND", Group::Plain), ("REWRITE", Group::Verb),
    ("RF", Group::Plain), ("RH", Group::Plain), ("RIGHT", Group::Plain), ("ROLLBACK", Group::Soft),
    ("ROUNDED", Group::Plain), ("RUN", Group::Plain), ("SAME", Group::Plain), ("SCREEN", Group::Plain),
    ("SD", Group::Soft), ("SEARCH", Group::Verb), ("SECTION", Group::Plain), ("SECURITY", Group::Soft),
    ("SEGMENT", Group::Plain), ("SEGMENT-LIMIT", Group::Plain), ("SELECT", Group::Plain), ("SEND", Group::Verb),
    ("SENTENCE", Group::Plain), ("SEPARATE", Group::Plain), ("SEQUENCE", Group::Plain), ("SEQUENTIAL", Group::Plain),
    ("SET", Group::Verb), ("SIGN", Group::Plain), ("SIZE", Group::Plain), ("SORT", Group::Verb),
    ("SORT-MERGE", Group::Plain), ("SOURCE", Group::Plain), ("SOURCE-COMPUTER", Group::Soft),
    ("SPACE", Group::Constant), ("SPACES", Group::Constant), ("SPECIAL-NAMES", Group::Soft), ("SQL", Group::Soft),
    ("SQLIMS", Group::Soft), ("STANDARD", Group::Plain), ("STANDARD-1", Group::Plain), ("STANDARD-2", Group::Plain),
    ("START", Group::Verb), ("STATUS", Group::Plain), ("STOP", Group::Verb), ("STRING", Group::Verb),
    ("SUB-QUEUE-1", Group::Plain), ("SUB-QUEUE-2", Group::Plain), ("SUB-QUEUE-3", Group::Plain),
    ("SUBTRACT", Group::Verb), ("SUM", Group::Plain), ("SUPPRESS", Group::Verb), ("SYMBOLIC", Group::Plain),
    ("SYNC", Group::Plain), ("SYNCHRONIZED", Group::Plain), ("TABLE", Group::Plain), ("TALLYING", Group::Plain),
    ("TAPE", Group::Plain), ("TERMINAL", Group::Plain), ("TERMINATE", Group::Verb), ("TEST", Group::Plain),
    ("TEXT", Group::Plain), ("THAN", Group::Plain), ("THEN", Group::Plain), ("THROUGH", Group::Plain),
    ("THRU", Group::Plain), ("TIME", Group::Plain), ("TIMES", Group::Plain), ("TO", Group::Plain),
    ("TOP", Group::Plain), ("TRAILING", Group::Plain), ("TRANSFORM", Group::Verb), ("TRUE", Group::Constant),
    ("TYPE", Group::Plain), ("UNIT", Group::Plain), ("UNLOCK", Group::Verb), ("UNSTRING", Group::Verb),
    ("UNTIL", Group::Plain), ("UP", Group::Plain), ("UPON", Group::Plain), ("USAGE", Group::Plain),
    ("USE", Group::Verb), ("USING", Group::Plain), ("VALUE", Group::Plain), ("VALUES", Group::Plain),
    ("VARYING", Group::Plain), ("WHEN", Group::Plain), ("WITH", Group::Plain), ("WORDS", Group::Plain),
    ("WORKING-STORAGE", Group::Plain), ("WRITE", Group::Verb), ("XML", Group::Soft), ("ZERO", Group::Constant),
    ("ZEROES", Group::Constant), ("ZEROS", Group::Constant),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_word_is_found_in_any_case() {
        assert!(WORDS.windows(2).all(|pair| pair[0].0 < pair[1].0));
        assert_eq!(BUCKETS[26], WORDS.len());
        assert!(WORDS.iter().all(|&(word, group)| known(word.to_ascii_lowercase().as_bytes()) == Some((word, group))));
        assert_eq!(known(b"Move"), Some(("MOVE", Group::Verb)));
        assert_eq!(known(b"MOVE-IT"), None);
        assert_eq!(known(b"123"), None);
    }
}
