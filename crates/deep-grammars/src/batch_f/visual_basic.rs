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
