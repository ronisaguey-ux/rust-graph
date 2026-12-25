//! Visual Basic: line-oriented modules, classes and procedures.
//!
//! VB is defined by its lines. The lexer emits a `NEWLINE` token for every
//! physical line end (`_` before it joins the next line instead), `'` starts a
//! comment to the end of the line, and keywords are matched after folding to
//! upper case, because VB does not care about their case.
//!
//! What is missing, named here rather than accepted silently:
//!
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

    _line: NEWLINE | COLON | _statement,
    /// A statement ends at a line break or at `:`, VB's statement separator.
    _line_end: NEWLINE | COLON,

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
        | &("If") if_statement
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

    import_statement: "Imports" dotted_name _line_end,
    option_statement: "Option" ("Strict" | "Explicit" | "Compare" | "Infer") ("On" | "Off" | "Text" | "Binary") _line_end,

    /// An attribute line: `<Serializable()>`, `<Attr(x, Name:=y)>`, the
    /// multi-line form (the lexer joins it, see `continues_line`) and the
    /// inline form `<Attr()> Public Sub`. The line break after `>` is
    /// optional, so an attribute written on the same line as the declaration
    /// it decorates is read as two statements and not as an error. Attribute
    /// contents are metadata: the rule names them and reads nothing from them.
    attribute_statement: attribute_section [_line_end],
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
    namespace_block: "Namespace" dotted_name _line_end _line* "End" "Namespace" _line_end,

    type_keyword: "Class" | "Module" | "Structure" | "Interface",
    enum_block: "Enum" _name ["As" _type] _line_end _enum_line* "End" "Enum" _line_end,
    _enum_line: _line_end | "," | enum_member,
    /// The trailing comma is separate: implicit continuation joins a member
    /// ended by `,` with the next one, so the member may end at a comma.
    enum_member: _name ["=" _expression] [","] [_line_end],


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
    type_block_body: type_keyword _name [type_arguments] _line_end _line* "End" type_keyword _line_end,
    routine_definition: routine_head _line_end _line* "End" routine_end _line_end,
    routine_end: "Sub" | "Function" | "Property",
    field_declaration: declarator ("," declarator)* _line_end,
    const_declaration: constant_statement,
    accessor_block:
        "Get" _line_end _line* "End" "Get" _line_end
        | "Set" [parameter_list] _line_end _line* "End" "Set" _line_end,
    event_declaration: "Event" _member [parameter_list] ["As" _type] _line_end,
    delegate_declaration: "Delegate" ("Sub" | "Function") _name [routine_generics] ["As" _type] _line_end,
    operator_declaration: "Operator" operator_token parameter_list ["As" _type] _line_end _line* "End" "Operator" _line_end,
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
    _handles_targets: _name ("." _member)* ("," _name ("." _member)*)*,
    _implements_targets: _type ("," _type)*,

    parameter_list: "(" [_parameter %? ","] ")",
    _parameter:
        attribute_section* ["Optional"] ["ByVal" | "ByRef"] ["ParamArray"] _name [array_bounds] ["As" _type] ["=" _expression],

    _type: dotted_name [_type_suffix],
    /// `As List(Of String)()`, `As Integer?`, `As ConversionClass()()`:
    /// generic arguments, an array rank and nullability, in the orders VB
    /// allows; the `Of` predicate tells the two `(` forms apart.
    _type_suffix:
        &(type_arguments) type_arguments array_bounds* ["?"]
        | "?" array_bounds*
        | array_bounds+ ["?"],
    type_arguments: "(" "Of" _type ("," _type)* ")",
    /// `(10)`, `()`, `(1, 2)` or `(,)`: index bounds or an array rank.
    array_bounds: "(" [_expression] ("," [_expression])* ")",

    variable_statement: ("Dim" | "Static") declarator ("," declarator)* _line_end,
    constant_statement: "Const" _name array_bounds* ["As" _type] "=" _expression _line_end,
    declarator: _name array_bounds* [as_clause] ["=" _expression],
    as_clause: "As" (object_creation | _type),
    object_creation: "New" dotted_name [_new_suffix] [array_literal],
    _new_suffix: &(type_arguments) type_arguments [argument_list] | argument_list,
    /// An array or collection initializer: `{1, 2}`, `New Integer(max) {}` and the
    /// multi-line form, one element per line, that the runtime sources lean on.
    array_literal: "{" NEWLINE* _array_item* NEWLINE* "}",
    _array_item: _expression [","] NEWLINE*,

    if_statement: "If" _expression "Then" if_tail,
    /// After `Then`: a block (a line break or `:` starts it), or one whole
    /// statement on the same line, the single-line `If x Then y = 1`.
    if_tail:
        _line_end _line* elseif_clause* [else_clause] "End" "If" _line_end
        | _inline_statement ["Else" _inline_statement] _line_end,
    elseif_clause: "ElseIf" _expression "Then" (_line_end _line* | _inline_statement _line_end),
    else_clause: "Else" (_line_end _line* | _inline_statement _line_end),
    /// One statement that does not end the line: the body of a single-line
    /// `If` and of the cases below.
    _inline_statement:
        "Return" [_expression]
        | "Exit" ("Sub" | "Function" | "For" | "Do" | "While" | "Try" | "Select" | "Property")
        | "Continue" ("For" | "Do" | "While")
        | "GoTo" (IDENT | NUMBER)
        | "Throw" [_expression]
        | _expression,

    for_statement:
        "For" _name ["As" _type] "=" _expression "To" _expression ["Step" _expression] _line_end _line* "Next" [_name] _line_end,
    for_each_statement:
        "For" "Each" _name ["As" _type] "In" _expression _line_end _line* "Next" [_name] _line_end,

    while_statement: "While" _expression _line_end _line* "End" "While" _line_end,
    do_statement: "Do" [loop_condition] _line_end _line* "Loop" [loop_condition] _line_end,
    loop_condition: ("While" | "Until") _expression,

    select_statement:
        "Select" ["Case"] _expression _line_end (_line_end | case_clause)* "End" "Select" _line_end,
    case_clause: "Case" (case_values | "Else") _line_end _line*,
    case_values: _case_value ("," _case_value)*,
    _case_value: "Is" comparison_operator _expression | _expression ["To" _expression],
    comparison_operator: "=" | "<>" | "<" | ">" | "<=" | ">=",

    try_statement: "Try" _line_end _line* catch_clause* [finally_clause] "End" "Try" _line_end,
    catch_clause: "Catch" [_name ["As" _type]] ["When" _expression] _line_end _line*,
    finally_clause: "Finally" _line_end _line*,

    with_statement: "With" _expression _line_end _line* "End" "With" _line_end,
    using_statement: "Using" using_body _line_end _line* "End" "Using" _line_end,
    using_body:
        &(IDENT "As") _name "As" (object_creation | _type) ["=" _expression]
        | &(IDENT "=") _name "=" _expression
        | _expression,
    synclock_block: "SyncLock" _expression _line_end _line* "End" "SyncLock" _line_end,
    inherits_statement: "Inherits" _type _line_end,
    implements_statement: "Implements" _type ("," _type)* _line_end,
    goto_statement: "GoTo" (IDENT | NUMBER) _line_end,
    /// `name:` on its own or with the statement it labels on the same line.
    /// The `:` predicate that tells a label from an expression lives in
    /// `_statement`, where it starts an alternative.
    label_statement: IDENT ":" [_line_end | _statement],
    redim_statement: "ReDim" ["Preserve"] _name array_bounds ("," _name array_bounds)* _line_end,

    return_statement: "Return" [_expression] _line_end,
    throw_statement: "Throw" [_expression] _line_end,
    exit_statement: "Exit" ("Sub" | "Function" | "For" | "Do" | "While" | "Try" | "Select" | "Property") _line_end,
    continue_statement: "Continue" ("For" | "Do" | "While") _line_end,

    assignment_statement: _name "=" _expression _line_end,
    call_keyword_statement: "Call" _expression _line_end,
    call_statement: _expression _line_end,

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
        postfix "." _member => member_access,
    },

    /// `TypeOf x Is T`: the operand and `Is T` are already an expression (a
    /// comparison), so the node only marks the prefix the lexer had to read.
    type_of_expression: "TypeOf" _expression,

    _primary:
        type_of_expression
        | address_of_expression
        | inline_if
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
    /// A name after `.`: VB reads a keyword there as a member name
    /// (`AttributeTargets.Class`, `MyBase.New()`, `x.End`).
    _member:
        _name
        | "New" | "Class" | "Get" | "Set" | "Sub" | "Function" | "Property" | "If" | "Then" | "Else" | "End"
        | "For" | "Next" | "While" | "Until" | "Do" | "Loop" | "Select" | "Case" | "Try" | "Catch" | "Finally"
        | "Throw" | "Return" | "Exit" | "Continue" | "With" | "Using" | "Imports" | "Namespace" | "Module"
        | "Structure" | "Interface" | "Enum" | "Dim" | "Const" | "As" | "Not" | "And" | "Or" | "Xor" | "Mod"
        | "Like" | "Is" | "IsNot" | "Of" | "TypeOf" | "ByVal" | "ByRef" | "Optional" | "Public" | "Private"
        | "Protected" | "Friend" | "Shared" | "Static" | "ReadOnly" | "Overrides" | "Overridable" | "MustOverride"
        | "MustInherit" | "NotInheritable" | "ParamArray" | "Event" | "Delegate" | "Operator" | "AddressOf"
        | "Handles" | "When" | "GoTo" | "ReDim" | "SyncLock" | "Inherits" | "Implements" | "Call" | "Option"
        | "Strict" | "Explicit" | "Infer" | "Nothing" | "True" | "False",
    address_of_expression: "AddressOf" _name,
    /// The `If(cond, a, b)` ternary function, which shares `If` with the statement.
    inline_if: "If" inline_if_arguments,
    inline_if_arguments: "(" _expression "," _expression ["," _expression] ")",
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
