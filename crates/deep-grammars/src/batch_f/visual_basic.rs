//! Visual Basic: line-oriented modules, classes and procedures.
//!
//! VB is defined by its lines. The lexer emits a `NEWLINE` token for every
//! physical line end (`_` before it joins the next line instead), `'` starts a
//! comment to the end of the line, and keywords are matched after folding to
//! upper case, because VB does not care about their case.
//!
//! What is missing, named here rather than accepted silently:
//!
//! - **A single-line `If x Then y = 1` is not modelled.** A statement body is a
//!   run of lines that ends at `End If`, so the one-line form has nowhere to go
//!   and is reported as an error rather than silently accepted.
//! - **`=` is one operator.** VB uses it for assignment and for equality, so
//!   `If x = 1 Then` contains an `assignment` node in this tree. The line is
//!   parsed the way VB's own grammar would parse it; only the node's name is
//!   misleading.
//! - **`WithEvents`** is not modelled, and the `End` keyword is not checked
//!   against the procedure's head.
//! - **A `#date#` literal** is one token, so its separators are not checked.

use super::super::batch_d::lex;
use crate::deep::lexer::Cursor;
use crate::deep::syntax::{Kind, COMMENT, UNKNOWN, WHITESPACE};

rust_graph_deep::grammar! { VISUAL_BASIC {
    name = "visual-basic";
    lex = lex_vb;

    tokens {
        NEWLINE = "newline",
        LPAREN = "(" open parens,
        RPAREN = ")" close parens,
        LBRACKET = "[" open brackets,
        RBRACKET = "]" close brackets,
        LBRACE = "{" open braces,
        RBRACE = "}" close braces,
        COMMA = ",",
        DOT = ".",
        COLON = ":",
        ASSIGN = "=",
        EQ = "==",
        NE = "<>",
        LT = "<",
        GT = ">",
        LE = "<=",
        GE = ">=",
        PLUS = "+",
        MINUS = "-",
        STAR = "*",
        SLASH = "/",
        BACKSLASH = "\\",
        CARET = "^",
        AMP = "&",
        QUESTION = "?",
        HASH = "#",
        IDENT = "identifier",
        NUMBER = "number",
        STRING = "string",
        DATE = "date",
        BAD_STRING = "bad_string" bad,

        KW_IMPORTS = "Imports",
        KW_NAMESPACE = "Namespace",
        KW_MODULE = "Module",
        KW_CLASS = "Class",
        KW_STRUCTURE = "Structure",
        KW_INTERFACE = "Interface",
        KW_ENUM = "Enum",
        KW_SUB = "Sub",
        KW_FUNCTION = "Function",
        KW_PROPERTY = "Property",
        KW_GET = "Get",
        KW_SET = "Set",
        KW_DIM = "Dim",
        KW_CONST = "Const",
        KW_AS = "As",
        KW_NEW = "New",
        KW_RETURN = "Return",
        KW_IF = "If",
        KW_THEN = "Then",
        KW_ELSEIF = "ElseIf",
        KW_ELSE = "Else",
        KW_END = "End",
        KW_FOR = "For",
        KW_TO = "To",
        KW_STEP = "Step",
        KW_NEXT = "Next",
        KW_EACH = "Each",
        KW_IN = "In",
        KW_WHILE = "While",
        KW_DO = "Do",
        KW_LOOP = "Loop",
        KW_UNTIL = "Until",
        KW_SELECT = "Select",
        KW_CASE = "Case",
        KW_IS = "Is",
        KW_TRY = "Try",
        KW_CATCH = "Catch",
        KW_FINALLY = "Finally",
        KW_THROW = "Throw",
        KW_EXIT = "Exit",
        KW_CONTINUE = "Continue",
        KW_WITH = "With",
        KW_USING = "Using",
        KW_BYVAL = "ByVal",
        KW_BYREF = "ByRef",
        KW_OPTIONAL = "Optional",
        KW_PUBLIC = "Public",
        KW_PRIVATE = "Private",
        KW_PROTECTED = "Protected",
        KW_FRIEND = "Friend",
        KW_SHARED = "Shared",
        KW_STATIC = "Static",
        KW_READONLY = "ReadOnly",
        KW_OVERRIDES = "Overrides",
        KW_MUSTINHERIT = "MustInherit",
        KW_NOTHING = "Nothing",
        KW_TRUE = "True",
        KW_FALSE = "False",
        KW_AND = "And",
        KW_OR = "Or",
        KW_NOT = "Not",
        KW_XOR = "Xor",
        KW_MOD = "Mod",
        KW_LIKE = "Like",
        KW_ANDALSO = "AndAlso",
        KW_ORELSE = "OrElse",
        KW_OF = "Of",
        KW_HANDLES = "Handles",
        KW_WHEN = "When",
        KW_ME = "Me",
        KW_TYPEOF = "TypeOf",
        KW_ISNOT = "IsNot",
        KW_OPTION = "Option",
        KW_STRICT = "Strict",
        KW_EXPLICIT = "Explicit",
        KW_COMPARE = "Compare",
        KW_INFER = "Infer",
        KW_ON = "On",
        KW_OFF = "Off",
        KW_TEXT = "Text",
        KW_BINARY = "Binary",
        KW_GOTO = "GoTo",
        KW_REDIM = "ReDim",
        KW_PRESERVE = "Preserve",
        KW_SYNCLOCK = "SyncLock",
        KW_INHERITS = "Inherits",
        KW_IMPLEMENTS = "Implements",
        KW_MYBASE = "MyBase",
        KW_MYCLASS = "MyClass",
        KW_CALL = "Call",
        KW_OVERLOADS = "Overloads",
        KW_SHADOWS = "Shadows",
        KW_OVERRIDABLE = "Overridable",
        KW_NOTOVERRIDABLE = "NotOverridable",
        KW_MUSTOVERRIDE = "MustOverride",
        KW_NOTINHERITABLE = "NotInheritable",
        KW_PARTIAL = "Partial",
        KW_DEFAULT = "Default",
        KW_WIDENING = "Widening",
        KW_NARROWING = "Narrowing",
        KW_ITERATOR = "Iterator",
        KW_WRITEONLY = "WriteOnly",
        KW_PARAMARRAY = "ParamArray",
        KW_EVENT = "Event",
        KW_DELEGATE = "Delegate",
        KW_OPERATOR = "Operator",
        KW_ADDRESSOF = "AddressOf",
    }

    source: _line*,

    _line: NEWLINE | _statement,

    _statement:
        attribute_statement
        | option_statement
        | import_statement
        | namespace_block
        | inherits_statement
        | implements_statement
        | goto_statement
        | &(IDENT ":") label_statement
        | redim_statement
        | synclock_block
        | unmodified_declaration
        | declaration
        | enum_block
        | variable_statement
        | constant_statement
        | if_statement
        | for_statement
        | for_each_statement
        | while_statement
        | do_statement
        | select_statement
        | try_statement
        | with_statement
        | using_statement
        | return_statement
        | throw_statement
        | exit_statement
        | continue_statement
        | call_keyword_statement
        | &(IDENT "=") assignment_statement
        | call_statement,

    import_statement: "Imports" dotted_name NEWLINE,
    option_statement: "Option" ("Strict" | "Explicit" | "Compare" | "Infer") ("On" | "Off" | "Text" | "Binary") NEWLINE,

    /// An attribute line: `<Serializable()>`, `<Attr(x, Name:=y)>`, the
    /// multi-line form (the lexer joins it, see `continues_line`) and the
    /// inline form `<Attr()> Public Sub`. The line break after `>` is
    /// optional, so an attribute written on the same line as the declaration
    /// it decorates is read as two statements and not as an error. Attribute
    /// contents are metadata: the rule names them and reads nothing from them.
    attribute_statement: attribute_section NEWLINE?,
    attribute_section: "<" _attribute ("," _attribute)* ">",
    _attribute:
        &(IDENT ":") attribute_target _attribute_name [attribute_arguments]
        | _attribute_name [attribute_arguments],
    attribute_target: IDENT ":",
    _attribute_name: _name ("." _name)*,
    attribute_arguments: "(" [_attribute_argument %? ","] ")",
    _attribute_argument: &(IDENT ":" "=") named_attribute_argument | _expression,
    named_attribute_argument: _name ":" "=" _expression,
    dotted_name: _name ("." _name)*,
    namespace_block: "Namespace" dotted_name NEWLINE _line* "End" "Namespace" NEWLINE,

    type_keyword: "Class" | "Module" | "Structure" | "Interface",
    enum_block: "Enum" _name ["As" _type] NEWLINE _enum_line* "End" "Enum" NEWLINE,
    _enum_line: NEWLINE | "," | enum_member,
    /// The trailing comma is separate: implicit continuation joins a member
    /// ended by `,` with the next one, so the member may end at a comma.
    enum_member: _name ["=" _expression] [","] NEWLINE?,


    _modifier:
        "Public"
        | "Private"
        | "Protected"
        | "Friend"
        | "Shared"
        | "ReadOnly"
        | "WriteOnly"
        | "Overrides"
        | "Overridable"
        | "NotOverridable"
        | "MustOverride"
        | "MustInherit"
        | "NotInheritable"
        | "Overloads"
        | "Shadows"
        | "Partial"
        | "Default"
        | "Widening"
        | "Narrowing"
        | "Iterator",

    /// A class, module, `Sub`/`Function`/`Property` or field. All four may open
    /// with the same modifier (`Public Class`, `Public Sub`, `Public Title As
    /// String`), so the prefix is one rule and the kind inside it says which
    /// form was read. Splitting them would need a predicate naming a modifier,
    /// and a predicate may not.
    declaration: _modifier+ declaration_kind,
    unmodified_declaration:
        type_block_body
        | routine_definition
        | accessor_block
        | event_declaration
        | delegate_declaration
        | operator_declaration,
    declaration_kind:
        type_block_body
        | routine_definition
        | field_declaration
        | const_declaration
        | enum_block
        | accessor_block
        | event_declaration
        | delegate_declaration
        | operator_declaration,
    type_block_body: type_keyword _name [type_arguments] NEWLINE _line* "End" type_keyword NEWLINE,
    routine_definition: routine_head NEWLINE _line* "End" routine_end NEWLINE,
    routine_end: "Sub" | "Function" | "Property",
    field_declaration: declarator ("," declarator)* NEWLINE,
    const_declaration: constant_statement,
    accessor_block:
        "Get" NEWLINE _line* "End" "Get" NEWLINE
        | "Set" [parameter_list] NEWLINE _line* "End" "Set" NEWLINE,
    event_declaration: "Event" _name [parameter_list] ["As" _type] NEWLINE,
    delegate_declaration: "Delegate" ("Sub" | "Function") _name [routine_generics] ["As" _type] NEWLINE,
    operator_declaration: "Operator" operator_token parameter_list ["As" _type] NEWLINE _line* "End" "Operator" NEWLINE,
    operator_token:
        "=" | "+" | "-" | "*" | "/" | "\\" | "^" | "&" | "Like" | "Mod" | "And" | "Or" | "Xor" | "Not" | "<" "<" | ">" ">" | IDENT,

    /// `Sub`, `Function` and `Property` share one head rule: they differ only in
    /// the keyword, and a separate rule each would have the same first set as
    /// the others, which the DSL refuses. The `End` keyword is not checked
    /// against the head, so `End Function` may close a `Sub` here.
    routine_head:
        "Sub" "New" [parameter_list]
        | "Sub" _name [routine_generics] [routine_clauses]
        | "Function" _name [routine_generics] ["As" _type] [routine_clauses]
        | "Property" _name [parameter_list] ["As" _type] [routine_clauses],
    /// The type-parameter list of a generic routine and its parameters, in one
    /// rule: both start with `(`, so the `Of` predicate decides.
    routine_generics: &(type_arguments) type_arguments [parameter_list] | parameter_list,
    routine_clauses: ["Handles" _handles_targets] ["Implements" _implements_targets],
    _handles_targets: _name ("." _name)* ("," _name ("." _name)*)*,
    _implements_targets: _type ("," _type)*,

    parameter_list: "(" [_parameter %? ","] ")",
    _parameter:
        attribute_section* ["Optional"] ["ByVal" | "ByRef"] ["ParamArray"] _name [array_bounds] ["As" _type] ["=" _expression],

    _type: dotted_name [_type_suffix],
    /// `As List(Of String)()`: generic arguments and an array rank, in either
    /// order; the `Of` predicate tells the two `(` forms apart.
    _type_suffix: &(type_arguments) type_arguments [array_bounds] | array_bounds,
    type_arguments: "(" "Of" _type ("," _type)* ")",
    /// `(10)`, `()`, `(1, 2)` or `(,)`: index bounds or an array rank.
    array_bounds: "(" [_expression] ("," [_expression])* ")",

    variable_statement: ("Dim" | "Static") declarator ("," declarator)* NEWLINE,
    constant_statement: "Const" _name [array_bounds] ["As" _type] "=" _expression NEWLINE,
    declarator: _name [array_bounds] [as_clause] ["=" _expression],
    as_clause: "As" (object_creation | _type),
    object_creation: "New" dotted_name [_new_suffix] [array_literal],
    _new_suffix: &(type_arguments) type_arguments [argument_list] | argument_list,
    /// An array or collection initializer: `{1, 2}`, `New Integer(max) {}` and the
    /// multi-line form, one element per line, that the runtime sources lean on.
    array_literal: "{" NEWLINE* _array_item* NEWLINE* "}",
    _array_item: _expression [","] NEWLINE*,

    if_statement: "If" _expression "Then" NEWLINE _line* elseif_clause* [else_clause] "End" "If" NEWLINE,
    elseif_clause: "ElseIf" _expression "Then" NEWLINE _line*,
    else_clause: "Else" NEWLINE _line*,

    for_statement:
        "For" _name ["As" _type] "=" _expression "To" _expression ["Step" _expression] NEWLINE _line* "Next" [_name] NEWLINE,
    for_each_statement:
        "For" "Each" _name ["As" _type] "In" _expression NEWLINE _line* "Next" [_name] NEWLINE,

    while_statement: "While" _expression NEWLINE _line* "End" "While" NEWLINE,
    do_statement: "Do" [loop_condition] NEWLINE _line* "Loop" [loop_condition] NEWLINE,
    loop_condition: ("While" | "Until") _expression,

    select_statement:
        "Select" ["Case"] _expression NEWLINE case_clause* "End" "Select" NEWLINE,
    case_clause: "Case" (case_values | "Else") NEWLINE _line*,
    case_values: _case_value ("," _case_value)*,
    _case_value: "Is" comparison_operator _expression | _expression ["To" _expression],
    comparison_operator: "=" | "<>" | "<" | ">" | "<=" | ">=",

    try_statement: "Try" NEWLINE _line* catch_clause* [finally_clause] "End" "Try" NEWLINE,
    catch_clause: "Catch" [_name ["As" _type]] ["When" _expression] NEWLINE _line*,
    finally_clause: "Finally" NEWLINE _line*,

    with_statement: "With" _expression NEWLINE _line* "End" "With" NEWLINE,
    using_statement: "Using" using_body NEWLINE _line* "End" "Using" NEWLINE,
    using_body:
        &(IDENT "As") _name "As" (object_creation | _type) ["=" _expression]
        | &(IDENT "=") _name "=" _expression
        | _expression,
    synclock_block: "SyncLock" _expression NEWLINE _line* "End" "SyncLock" NEWLINE,
    inherits_statement: "Inherits" _type NEWLINE,
    implements_statement: "Implements" _type ("," _type)* NEWLINE,
    goto_statement: "GoTo" (IDENT | NUMBER) NEWLINE,
    /// `name:` on its own or with the statement it labels on the same line.
    /// The `:` predicate that tells a label from an expression lives in
    /// `_statement`, where it starts an alternative.
    label_statement: IDENT ":" [NEWLINE | _statement],
    redim_statement: "ReDim" ["Preserve"] _name array_bounds ("," _name array_bounds)* NEWLINE,

    return_statement: "Return" [_expression] NEWLINE,
    throw_statement: "Throw" [_expression] NEWLINE,
    exit_statement: "Exit" ("Sub" | "Function" | "For" | "Do" | "While" | "Try" | "Select" | "Property") NEWLINE,
    continue_statement: "Continue" ("For" | "Do" | "While") NEWLINE,

    assignment_statement: _name "=" _expression NEWLINE,
    call_keyword_statement: "Call" _expression NEWLINE,
    call_statement: _expression NEWLINE,

    argument_list: "(" [_argument %? ","] ")",
    _argument: _expression,

    _expression: precedence _primary {
        right "=" => assignment,
        left "OrElse" | "Or" | "Xor" => logical_or,
        left "AndAlso" | "And" => logical_and,
        left "<>" | "<" | ">" | "<=" | ">=" | "Is" | "IsNot" | "Like" => comparison,
        left "&" => concatenation,
        left "+" | "-" => additive,
        left "Mod" => modulo,
        left "*" | "/" => multiplicative,
        left "\\" => integer_division,
        right "^" => power,
        prefix "Not" | "-" | "+" => unary,
        postfix &(type_arguments) type_arguments => generic,
        postfix argument_list => call,
        postfix "." _name => member_access,
    },

    /// `TypeOf x Is T`: the operand and `Is T` are already an expression (a
    /// comparison), so the node only marks the prefix the lexer had to read.
    type_of_expression: "TypeOf" _expression,

    _primary:
        type_of_expression
        | address_of_expression
        | _name
        | NUMBER
        | STRING
        | DATE
        | "Nothing"
        | "True"
        | "False"
        | parenthesized_expression
        | object_creation
        | array_literal,

    /// Names plus the words VB only reserves in context (`System.Text`,
    /// `Option Compare Text`, `ReDim Preserve`): a member access may use them.
    _name:
        IDENT
        | "Me"
        | "MyBase"
        | "MyClass"
        | "Text"
        | "On"
        | "Off"
        | "Binary"
        | "Compare"
        | "Default"
        | "Preserve"
        | "Iterator"
        | "Partial"
        | "Overloads"
        | "Shadows"
        | "Widening"
        | "Narrowing"
        | "WriteOnly",
    address_of_expression: "AddressOf" _name,
    parenthesized_expression: "(" _expression ")",
} }

pub fn lex_vb(c: &mut Cursor) -> Kind {
    let byte = c.peek();
    match byte {
        b' ' | b'\t' | b'\x0c' => {
            c.eat_while(|byte| matches!(byte, b' ' | b'\t' | b'\x0c'));
            WHITESPACE
        }
        b'\n' => {
            c.bump();
            if continues_line(c.previous()) { WHITESPACE } else { NEWLINE }
        }
        b'\r' => {
            c.bump();
            c.eat(b'\n');
            if continues_line(c.previous()) { WHITESPACE } else { NEWLINE }
        }
        b'_' if matches!(c.peek_at(1), b'\n' | b'\r') => {
            c.bump();
            c.eat(b'\r');
            c.eat(b'\n');
            WHITESPACE
        }
        b'\'' => {
            lex::line_comment(c);
            COMMENT
        }
        b'"' => {
            c.bump();
            if c.quoted(b'"', true) {
                // `"a"c` is a character literal: the `c` belongs to the token.
                if matches!(c.peek(), b'c' | b'C') && !lex::is_word_byte(c.peek_at(1)) {
                    c.bump();
                }
                STRING
            } else {
                BAD_STRING
            }
        }
        b'#' => {
            // `#If`, `#Region`, `#Const`: a preprocessor line, not a date.
            if directive(c.rest()) {
                lex::line_comment(c);
                return COMMENT;
            }
            c.bump();
            c.eat_while(|byte| byte != b'#' && byte != b'\n' && byte != b'\r');
            c.eat(b'#');
            DATE
        }
        b'0'..=b'9' => { lex::number(c); number_suffix(c); NUMBER }
        b'.' if c.peek_at(1).is_ascii_digit() => { c.bump(); lex::number(c); number_suffix(c); NUMBER }
        b'a'..=b'z' | b'A'..=b'Z' | b'_' | b'[' => {
            if byte == b'[' {
                // `[If]` escapes a keyword as a name.
                c.bump();
                c.eat_while(|byte| byte != b']' && byte != b'\n');
                c.eat(b']');
                return IDENT;
            }
            let start = c.rest();
            let length = c.eat_while(lex::is_word_byte);
            let text = &start[..length];
            if text.eq_ignore_ascii_case(b"REM") {
                lex::line_comment(c);
                return COMMENT;
            }
            keyword(&lex::upper(text))
        }
        b'{' => { c.bump(); LBRACE }
        b'}' => { c.bump(); RBRACE }
        b'(' => { c.bump(); LPAREN }
        b')' => { c.bump(); RPAREN }
        b']' => { c.bump(); RBRACKET }
        b',' => { c.bump(); COMMA }
        b'.' => { c.bump(); DOT }
        b':' => { c.bump(); COLON }
        b'=' => { c.bump(); ASSIGN }
        b'<' if c.peek_at(1) == b'=' => { c.bump_n(2); LE }
        b'<' if c.peek_at(1) == b'>' => { c.bump_n(2); NE }
        b'<' => { c.bump(); LT }
        b'>' if c.peek_at(1) == b'=' => { c.bump_n(2); GE }
        b'>' => { c.bump(); GT }
        b'+' => { c.bump(); PLUS }
        b'-' => { c.bump(); MINUS }
        b'*' => { c.bump(); STAR }
        b'/' => { c.bump(); SLASH }
        b'\\' => { c.bump(); BACKSLASH }
        b'^' => { c.bump(); CARET }
        b'&' if matches!(c.peek_at(1), b'H' | b'h' | b'O' | b'o' | b'B' | b'b') && c.peek_at(2).is_ascii_alphanumeric() => {
            // `&HFF`, `&O17`, `&B101` with an optional type suffix: one number.
            c.bump_n(2);
            c.eat_while(|byte| byte.is_ascii_alphanumeric() || byte == b'_');
            NUMBER
        }
        b'&' => { c.bump(); AMP }
        b'?' => { c.bump(); QUESTION }
        _ => UNKNOWN,
    }
}

/// The VB type suffixes the shared number scanner does not know: `S` (Short)
/// and `R` (Double). Only eaten at a word boundary, so `1Step` stays a number
/// and a name.
fn number_suffix(c: &mut Cursor) {
    if matches!(c.peek(), b's' | b'S' | b'r' | b'R') && !lex::is_word_byte(c.peek_at(1)) {
        c.bump();
    }
}

/// `#If`, `#Region`, `#Const`, … are preprocessor lines. The lexer reads them
/// as comments: both branches of a `#If` stay in the token stream, so the code
/// in each still parses, and the directive itself is not a statement.
fn directive(text: &[u8]) -> bool {
    const WORDS: &[&[u8]] = &[
        b"IF", b"ELSE", b"ELSEIF", b"END", b"REGION", b"CONST", b"DISABLE", b"ENABLE", b"EXTERNALSOURCE", b"LINE",
    ];
    let mut rest = text;
    if rest.first() == Some(&b'#') {
        rest = &rest[1..];
    }
    while matches!(rest.first(), Some(b' ' | b'\t')) {
        rest = &rest[1..];
    }
    let length = rest.iter().take_while(|byte| byte.is_ascii_alphabetic()).count();
    let word = &rest[..length];
    WORDS.iter().any(|known| known.eq_ignore_ascii_case(word))
}

/// VB continues a statement on the next line when the line ends with an
/// operator, a comma or an opener (implicit line continuation). The lexer
/// joins the two lines by returning whitespace for the line break, exactly as
/// it does for an explicit `_` continuation, so the grammar sees one line.
fn continues_line(kind: Kind) -> bool {
    kind == COMMA
        || kind == LPAREN
        || kind == LBRACE
        || kind == LBRACKET
        || kind == ASSIGN
        || kind == AMP
        || kind == PLUS
        || kind == MINUS
        || kind == STAR
        || kind == SLASH
        || kind == BACKSLASH
        || kind == CARET
        || kind == DOT
        || kind == KW_AND
        || kind == KW_OR
        || kind == KW_XOR
        || kind == KW_MOD
        || kind == KW_LIKE
        || kind == KW_ANDALSO
        || kind == KW_ORELSE
}

fn keyword(text: &[u8]) -> Kind {
    match text {
        b"IMPORTS" => KW_IMPORTS,
        b"NAMESPACE" => KW_NAMESPACE,
        b"MODULE" => KW_MODULE,
        b"CLASS" => KW_CLASS,
        b"STRUCTURE" => KW_STRUCTURE,
        b"INTERFACE" => KW_INTERFACE,
        b"ENUM" => KW_ENUM,
        b"SUB" => KW_SUB,
        b"FUNCTION" => KW_FUNCTION,
        b"PROPERTY" => KW_PROPERTY,
        b"GET" => KW_GET,
        b"SET" => KW_SET,
        b"DIM" => KW_DIM,
        b"CONST" => KW_CONST,
        b"AS" => KW_AS,
        b"NEW" => KW_NEW,
        b"RETURN" => KW_RETURN,
        b"IF" => KW_IF,
        b"THEN" => KW_THEN,
        b"ELSEIF" => KW_ELSEIF,
        b"ELSE" => KW_ELSE,
        b"END" => KW_END,
        b"FOR" => KW_FOR,
        b"TO" => KW_TO,
        b"STEP" => KW_STEP,
        b"NEXT" => KW_NEXT,
        b"EACH" => KW_EACH,
        b"IN" => KW_IN,
        b"WHILE" => KW_WHILE,
        b"DO" => KW_DO,
        b"LOOP" => KW_LOOP,
        b"UNTIL" => KW_UNTIL,
        b"SELECT" => KW_SELECT,
        b"CASE" => KW_CASE,
        b"IS" => KW_IS,
        b"TRY" => KW_TRY,
        b"CATCH" => KW_CATCH,
        b"FINALLY" => KW_FINALLY,
        b"THROW" => KW_THROW,
        b"EXIT" => KW_EXIT,
        b"CONTINUE" => KW_CONTINUE,
        b"WITH" => KW_WITH,
        b"USING" => KW_USING,
        b"BYVAL" => KW_BYVAL,
        b"BYREF" => KW_BYREF,
        b"OPTIONAL" => KW_OPTIONAL,
        b"PUBLIC" => KW_PUBLIC,
        b"PRIVATE" => KW_PRIVATE,
        b"PROTECTED" => KW_PROTECTED,
        b"FRIEND" => KW_FRIEND,
        b"SHARED" => KW_SHARED,
        b"STATIC" => KW_STATIC,
        b"READONLY" => KW_READONLY,
        b"OVERRIDES" => KW_OVERRIDES,
        b"MUSTINHERIT" => KW_MUSTINHERIT,
        b"NOTHING" => KW_NOTHING,
        b"TRUE" => KW_TRUE,
        b"FALSE" => KW_FALSE,
        b"AND" => KW_AND,
        b"OR" => KW_OR,
        b"NOT" => KW_NOT,
        b"XOR" => KW_XOR,
        b"MOD" => KW_MOD,
        b"LIKE" => KW_LIKE,
        b"ANDALSO" => KW_ANDALSO,
        b"ORELSE" => KW_ORELSE,
        b"OF" => KW_OF,
        b"HANDLES" => KW_HANDLES,
        b"WHEN" => KW_WHEN,
        b"ME" => KW_ME,
        b"TYPEOF" => KW_TYPEOF,
        b"ISNOT" => KW_ISNOT,
        b"OPTION" => KW_OPTION,
        b"STRICT" => KW_STRICT,
        b"EXPLICIT" => KW_EXPLICIT,
        b"COMPARE" => KW_COMPARE,
        b"INFER" => KW_INFER,
        b"ON" => KW_ON,
        b"OFF" => KW_OFF,
        b"TEXT" => KW_TEXT,
        b"BINARY" => KW_BINARY,
        b"GOTO" => KW_GOTO,
        b"REDIM" => KW_REDIM,
        b"PRESERVE" => KW_PRESERVE,
        b"SYNCLOCK" => KW_SYNCLOCK,
        b"INHERITS" => KW_INHERITS,
        b"IMPLEMENTS" => KW_IMPLEMENTS,
        b"MYBASE" => KW_MYBASE,
        b"MYCLASS" => KW_MYCLASS,
        b"CALL" => KW_CALL,
        b"OVERLOADS" => KW_OVERLOADS,
        b"SHADOWS" => KW_SHADOWS,
        b"OVERRIDABLE" => KW_OVERRIDABLE,
        b"NOTOVERRIDABLE" => KW_NOTOVERRIDABLE,
        b"MUSTOVERRIDE" => KW_MUSTOVERRIDE,
        b"NOTINHERITABLE" => KW_NOTINHERITABLE,
        b"PARTIAL" => KW_PARTIAL,
        b"DEFAULT" => KW_DEFAULT,
        b"WIDENING" => KW_WIDENING,
        b"NARROWING" => KW_NARROWING,
        b"ITERATOR" => KW_ITERATOR,
        b"WRITEONLY" => KW_WRITEONLY,
        b"PARAMARRAY" => KW_PARAMARRAY,
        b"EVENT" => KW_EVENT,
        b"DELEGATE" => KW_DELEGATE,
        b"OPERATOR" => KW_OPERATOR,
        b"ADDRESSOF" => KW_ADDRESSOF,
        _ => IDENT,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::harness;

    const VALID: &[(&str, &[&str])] = &[
        ("ArrayInitializer.vb", &["unmodified_declaration"]),
        ("Attributes.vb", &["import_statement", "attribute_statement", "namespace_block"]),
        ("RoundTwo.vb", &["import_statement", "import_statement", "option_statement", "namespace_block"]),
        (
            "Structures.vb",
            &[
                "import_statement",
                "enum_block",
                "unmodified_declaration",
                "unmodified_declaration",
                "unmodified_declaration",
            ],
        ),
        ("TypeOfCheck.vb", &["unmodified_declaration"]),
        ("Module1.vb", &["import_statement", "import_statement", "unmodified_declaration"]),
        ("Report.vb", &["import_statement", "declaration"]),
        ("Service.vb", &["namespace_block"]),
    ];

    #[test]
    fn valid_fixtures() {
        harness::check_valid("visual_basic", &VISUAL_BASIC, VALID);
    }

    #[test]
    fn malformed_keeps_the_root() {
        harness::check_malformed(
            "malformed",
            "visual_basic_broken.vb",
            &VISUAL_BASIC,
            &["import_statement", "unmodified_declaration"],
        );
    }

    #[test]
    #[ignore]
    fn dump_top_level_kinds() {
        harness::dump("visual_basic", &VISUAL_BASIC);
        harness::dump("malformed", &VISUAL_BASIC);
    }

    #[test]
    fn lexes_case_insensitive_keywords_and_a_comment() {
        use crate::deep::lexer::{lex, Tokens};
        let src = b"dIm x As InTeGeR ' note\n";
        let mut tokens = Tokens::default();
        lex(src, &VISUAL_BASIC, &mut tokens);
        let kinds: Vec<&str> = (0..tokens.len())
            .map(|i| VISUAL_BASIC.name(tokens.kind[i]))
            .filter(|kind| *kind != "whitespace")
            .collect();
        assert_eq!(kinds, ["Dim", "identifier", "As", "identifier", "comment", "newline"]);
    }
}
