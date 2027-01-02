//! Visual Basic, `.vb` and the older dialects: types, routines, properties with
//! accessors, block and one-line statements, lambdas, queries and initialisers,
//! with the precedence levels of the language reference.
//!
//! `visual_basic_tokens` decides what each token is where it stands: whether a
//! line break ends a statement, opens a block or joins two lines, whether `=`
//! stores or compares, what a `(` and a `<` open. The lexer-side reader cuts
//! with the same file, and the grammar is left with no choice that depends on a
//! line or on the case of a word.
//!
//! Shapes worth knowing:
//!
//! - **A block opens with its line break and closes with its last words**: `End
//!   If`, `Next` and `Loop` are one token.
//! - **`Else`, `Case` and `Catch` divide a block**: each is a clause among the
//!   statements, which stay its siblings.
//! - **A declaration is an expression**: `a As B = c` assigns to a `typed` name,
//!   as a variable, a parameter, a field of a tuple or the variable of a `For`.
//! - **A type is an expression** that holds nothing looser than a bracket.
//! - **The items of a bracket and of a query are flat**: elements, separators
//!   and the words of a query are siblings.

use std::cell::RefCell;

use super::visual_basic_scan::lower;
use super::visual_basic_tokens::{Bracket, Class, Cutter, Level};
use crate::deep::lexer::Cursor;
use crate::deep::syntax::{Kind, COMMENT, UNKNOWN, WHITESPACE};

rust_graph_deep::grammar! { VISUAL_BASIC {
    name = "visual_basic";
    lex = lex_visual_basic;

    tokens {
        LPAREN = "(" open groups,
        RPAREN = ")" close groups,
        CALL_OPEN = "call_open" open calls,
        CALL_CLOSE = "call_close" close calls,
        BOUNDS_OPEN = "bounds_open" open bounds,
        BOUNDS_CLOSE = "bounds_close" close bounds,
        INDEX_OPEN = "[" open indices,
        INDEX_CLOSE = "]" close indices,
        TYPES_OPEN = "types_open" open types,
        TYPES_CLOSE = "types_close" close types,
        PARAMS_OPEN = "params_open" open params,
        PARAMS_CLOSE = "params_close" close params,
        LBRACE = "{" open arrays,
        RBRACE = "}" close arrays,
        MEMBERS_OPEN = "members_open" open members,
        MEMBERS_CLOSE = "members_close" close members,
        ATTRIBUTE_OPEN = "<" open attributes,
        ATTRIBUTE_CLOSE = ">" close attributes,
        BEGIN = "begin" open blocks,
        END = "end" close blocks,

        NEWLINE = "newline",
        ALSO = "also",
        LABEL = "label_name",
        COMMA = ",",
        /// The space before the arguments of a call without parentheses.
        ARGUMENT = "argument_space",
        ARGUMENT_COMMA = "argument_comma",
        DOT = ".",
        ASSIGN = "=",
        UPDATE = "update_operator",
        NAMED = ":=",
        QUESTION = "?",

        RANGE = "range_operator",
        XOR = "xor",
        OR = "or_operator",
        AND = "and_operator",
        NOT = "not",
        COMPARE = "comparison_operator",
        KW_IS = "is",
        SHIFT = "shift_operator",
        JOIN = "&",
        PLUS = "additive_operator",
        MODULO = "mod",
        QUOTIENT = "integer_division",
        TIMES = "multiplicative_operator",
        PREFIX = "prefix_operator",
        POWER = "^",

        IDENT = "identifier",
        CONSTANT = "constant",
        STRING = "string",
        BAD_STRING = "bad_string" bad,

        MODIFIER = "modifier",
        ROUTINE = "routine",
        TYPE = "type",
        LAMBDA_WORD = "lambda_word",
        QUERY_WORD = "query_word",
        QUERY_IN = "query_in",
        JUMP = "jump",
        ELSEIF = "elseif",
        KW_AS = "as",
        KW_NEW = "new",
        KW_WITH = "with",
        KW_FROM = "from",
        KW_IF = "if",
        KW_THEN = "then",
        KW_ELSE = "else",
        KW_FOR = "for",
        KW_EACH = "each",
        KW_IN = "in",
        KW_DO = "do",
        KW_WHILE = "while",
        KW_UNTIL = "until",
        KW_SELECT = "select",
        KW_CASE = "case",
        KW_TRY = "try",
        KW_CATCH = "catch",
        KW_WHEN = "when",
        KW_FINALLY = "finally",
        KW_USING = "using",
        KW_SYNCLOCK = "synclock",
        KW_RETURN = "return",
        KW_YIELD = "yield",
        KW_THROW = "throw",
        KW_ERROR = "error_word",
        KW_ERASE = "erase",
        KW_REDIM = "redim",
        KW_PRESERVE = "preserve",
        KW_ADDHANDLER = "addhandler",
        KW_REMOVEHANDLER = "removehandler",
        KW_RAISEEVENT = "raiseevent",
        KW_IMPORTS = "imports",
        KW_INHERITS = "inherits",
        KW_IMPLEMENTS = "implements",
        KW_HANDLES = "handles",
        KW_LIB = "lib",
        KW_ALIAS = "alias",
    }

    module: _lines,
    _lines: (NEWLINE | _statement | _clause)*,
    body: BEGIN _lines END,
    _list: _expression ("," [_expression])*,

    _statement:
        attribute_list
        | label_statement
        | declaration
        | typed_declaration
        | routine_definition
        | type_definition
        | if_statement
        | for_statement
        | do_statement
        | while_statement
        | select_statement
        | try_statement
        | with_statement
        | using_statement
        | synclock_statement
        | return_statement
        | yield_statement
        | throw_statement
        | error_statement
        | erase_statement
        | redim_statement
        | add_handler_statement
        | remove_handler_statement
        | raise_event_statement
        | imports_statement
        | inherits_statement
        | implements_statement
        | jump_statement
        | expression_statement,
    /// What divides the body of a statement.
    _clause: elseif_clause | else_clause | case_clause | catch_clause | finally_clause,

    attribute_list: ATTRIBUTE_OPEN (LABEL | _expression | ",")* ATTRIBUTE_CLOSE,
    label_statement: LABEL,
    expression_statement: _list,

    /// `Private a, b As C = d`, `Public Sub e()`, `Dim As T a, b`
    declaration: MODIFIER+ [routine_definition | type_definition | as_clause [_list] | _list],
    typed_declaration: as_clause [_list],
    routine_definition: ROUTINE [IDENT (DOT IDENT)*] _header* [body],
    _header: type_arguments | parameters | as_clause | initial_value | library | handles_clause | implements_clause,
    parameters: PARAMS_OPEN (_expression | as_clause | "," | MODIFIER | attribute_list)* PARAMS_CLOSE,
    initial_value: ASSIGN [_expression],
    library: ("lib" | "alias") [_expression],
    handles_clause: "handles" [_list],
    implements_clause: "implements" [_list],
    type_definition: TYPE (IDENT | DOT | type_arguments | parameters | as_clause | ASSIGN | CONSTANT)* [body],
    as_clause: "as" attribute_list* [_expression@type],

    /// `If a Then` and its lines, or what stands on the same line.
    if_statement: "if" [_expression] ["then"] [body | _inline],
    _inline: inline_body [else_clause [inline_body]] | else_clause [inline_body],
    inline_body: (ALSO | _statement)+,
    elseif_clause: ELSEIF [_expression] ["then"],
    else_clause: "else",
    for_statement: "for" ["each"] [_expression] ["in" [_expression]] [body] [_expression],
    do_statement: "do" [_until] [body] [_until],
    _until: while_clause | until_clause,
    while_clause: "while" [_expression],
    until_clause: "until" [_expression],
    while_statement: "while" [_expression] [body],
    select_statement: "select" [_expression] [body],
    case_clause: "case" ["else" | _list],
    try_statement: "try" [body],
    catch_clause: "catch" [_expression] [when_clause],
    when_clause: "when" [_expression],
    finally_clause: "finally",
    with_statement: "with" [_expression] [body],
    using_statement: "using" [_list] [body],
    synclock_statement: "synclock" [_expression] [body],

    return_statement: "return" [_expression],
    yield_statement: "yield" [_expression],
    throw_statement: "throw" [_list],
    error_statement: "error_word" [_list],
    erase_statement: "erase" [_list],
    redim_statement: "redim" ["preserve"] [_list],
    add_handler_statement: "addhandler" [_list],
    remove_handler_statement: "removehandler" [_list],
    raise_event_statement: "raiseevent" [_expression],
    imports_statement: "imports" [_list],
    inherits_statement: "inherits" [_list],
    implements_statement: "implements" [_list],
    /// `Exit Sub`, `GoTo a`, `On Error Resume Next`, `Option Strict On`
    jump_statement: JUMP (IDENT | CONSTANT | "," | PREFIX)*,

    _expression: precedence _primary {
        right ASSIGN => assignment,
        right UPDATE => assignment,
        right NAMED => named_argument,
        postfix as_clause => typed,
        left RANGE => binary,
        left XOR => binary,
        left OR => binary,
        left AND => binary,
        prefix NOT => unary,
        left COMPARE => binary,
        left KW_IS => type_test,
        left SHIFT => binary,
        left JOIN => binary,
        left PLUS => binary,
        left MODULO => binary,
        left QUOTIENT => binary,
        left TIMES => binary,
        prefix PREFIX => unary,
        left POWER => binary,
        type: postfix QUESTION => nullable,
        postfix member_access => member,
        postfix call_arguments => call,
        postfix type_arguments => generic,
        postfix bounds => array_type,
        postfix index_arguments => array_type,
        postfix command_arguments => command_call,
    },

    member_access: DOT [IDENT],
    call_arguments: CALL_OPEN _items CALL_CLOSE,
    type_arguments: TYPES_OPEN (_expression | "," | MODIFIER)* TYPES_CLOSE,
    bounds: BOUNDS_OPEN _items BOUNDS_CLOSE,
    index_arguments: INDEX_OPEN _items INDEX_CLOSE,
    command_arguments: ARGUMENT [_expression] (ARGUMENT_COMMA [_expression])*,
    _items: (_expression | ",")*,

    _primary:
        IDENT
        | CONSTANT
        | STRING
        | with_member
        | parenthesized_expression
        | array
        | members
        | new_expression
        | lambda
        | query,

    /// `.a`, a member of what the `With` around it is about.
    with_member: member_access,
    parenthesized_expression: "(" _items ")",
    array: "{" _items "}",
    members: MEMBERS_OPEN (_expression | "," | MODIFIER)* MEMBERS_CLOSE,
    new_expression: "new" [type_name] [call_arguments] bounds* [initializer | array],
    type_name: IDENT (member_access | type_arguments)*,
    initializer: ("with" | "from") [members | array],
    lambda: LAMBDA_WORD [parameters] [as_clause] [body | lambda_branch | _lambda_result],
    _lambda_result: ["throw" | "raiseevent" | "return"] _expression,
    lambda_branch: "if" _expression ["then"] _expression ["else" _expression],
    query: QUERY_WORD (&QUERY_WORD QUERY_WORD | query_source | _expression | ",")*,
    query_source: QUERY_IN [_expression],
} }

thread_local! {
    /// The brackets and blocks open in the file being lexed. A file is lexed in
    /// one pass from its first byte, where the cutter starts again.
    static CUTTER: RefCell<Cutter> = RefCell::new(Cutter::default());
}

pub fn lex_visual_basic(c: &mut Cursor) -> Kind {
    let start = c.pos();
    let (class, end, owes) = CUTTER.with(|cutter| {
        let mut cutter = cutter.borrow_mut();
        if start == 0 {
            cutter.reset();
        }
        let (class, end) = cutter.next(c.source(), start);
        (class, end, cutter.owes())
    });
    c.bump_n(end - start);
    c.owe(owes);
    match class {
        Class::Blank => WHITESPACE,
        Class::Comment => COMMENT,
        Class::Newline => NEWLINE,
        Class::Also => ALSO,
        Class::Label => LABEL,
        Class::Name => IDENT,
        Class::Constant => CONSTANT,
        Class::Text => STRING,
        Class::Broken => BAD_STRING,
        Class::Keyword => {
            let (word, length) = lower(c.source(), start);
            keyword(&word[..length])
        }
        Class::ElseIf => ELSEIF,
        Class::Jump => JUMP,
        Class::Modifier => MODIFIER,
        Class::Routine => ROUTINE,
        Class::Type => TYPE,
        Class::Lambda => LAMBDA_WORD,
        Class::Query => {
            let (word, length) = lower(c.source(), start);
            if &word[..length] == b"in" { QUERY_IN } else { QUERY_WORD }
        }
        Class::Open(bracket) => pair(bracket).0,
        Class::Close(bracket) => pair(bracket).1,
        Class::Comma => COMMA,
        Class::Argument => ARGUMENT,
        Class::ArgumentComma => ARGUMENT_COMMA,
        Class::Dot => DOT,
        Class::Assign => ASSIGN,
        Class::Update => UPDATE,
        Class::Named => NAMED,
        Class::Infix(level) => infix(level),
        Class::TypeTest => KW_IS,
        Class::Not => NOT,
        Class::Prefix => PREFIX,
        Class::Nullable => QUESTION,
        Class::Other => UNKNOWN,
    }
}

fn pair(bracket: Bracket) -> (Kind, Kind) {
    match bracket {
        Bracket::Group => (LPAREN, RPAREN),
        Bracket::Call => (CALL_OPEN, CALL_CLOSE),
        Bracket::Bounds => (BOUNDS_OPEN, BOUNDS_CLOSE),
        Bracket::Index => (INDEX_OPEN, INDEX_CLOSE),
        Bracket::Types => (TYPES_OPEN, TYPES_CLOSE),
        Bracket::Params => (PARAMS_OPEN, PARAMS_CLOSE),
        Bracket::Array => (LBRACE, RBRACE),
        Bracket::Members => (MEMBERS_OPEN, MEMBERS_CLOSE),
        Bracket::Attribute => (ATTRIBUTE_OPEN, ATTRIBUTE_CLOSE),
        Bracket::Block => (BEGIN, END),
    }
}

fn infix(level: Level) -> Kind {
    match level {
        Level::Range => RANGE,
        Level::Xor => XOR,
        Level::Or => OR,
        Level::And => AND,
        Level::Compare => COMPARE,
        Level::Shift => SHIFT,
        Level::Join => JOIN,
        Level::Plus => PLUS,
        Level::Modulo => MODULO,
        Level::Quotient => QUOTIENT,
        Level::Times => TIMES,
        Level::Power => POWER,
    }
}

fn keyword(word: &[u8]) -> Kind {
    match word {
        b"as" => KW_AS,
        b"new" => KW_NEW,
        b"with" => KW_WITH,
        b"from" => KW_FROM,
        b"if" => KW_IF,
        b"then" => KW_THEN,
        b"else" => KW_ELSE,
        b"for" => KW_FOR,
        b"each" => KW_EACH,
        b"in" => KW_IN,
        b"do" => KW_DO,
        b"while" => KW_WHILE,
        b"until" => KW_UNTIL,
        b"select" => KW_SELECT,
        b"case" => KW_CASE,
        b"try" => KW_TRY,
        b"catch" => KW_CATCH,
        b"when" => KW_WHEN,
        b"finally" => KW_FINALLY,
        b"using" => KW_USING,
        b"synclock" => KW_SYNCLOCK,
        b"return" => KW_RETURN,
        b"yield" => KW_YIELD,
        b"throw" => KW_THROW,
        b"error" => KW_ERROR,
        b"erase" => KW_ERASE,
        b"redim" => KW_REDIM,
        b"preserve" => KW_PRESERVE,
        b"addhandler" => KW_ADDHANDLER,
        b"removehandler" => KW_REMOVEHANDLER,
        b"raiseevent" => KW_RAISEEVENT,
        b"imports" => KW_IMPORTS,
        b"inherits" => KW_INHERITS,
        b"implements" => KW_IMPLEMENTS,
        b"handles" => KW_HANDLES,
        b"lib" => KW_LIB,
        b"alias" => KW_ALIAS,
        _ => UNKNOWN,
    }
}

#[cfg(test)]
mod tests {
    use super::super::harness;
    use super::super::visual_basic_tokens::{Bracket, Class, Cutter};
    use super::*;

    const VALID: &[(&str, &[&str])] = &[
        ("ArrayInitializer.vb", &["type_definition"]),
        ("Attributes.vb", &["imports_statement", "attribute_list", "type_definition"]),
        ("RoundTwo.vb", &["imports_statement", "imports_statement", "jump_statement", "type_definition"]),
        ("RoundThree.vb", &["imports_statement", "imports_statement", "jump_statement", "type_definition"]),
        (
            "Structures.vb",
            &["imports_statement", "type_definition", "type_definition", "type_definition", "type_definition"],
        ),
        ("TypeOfCheck.vb", &["type_definition"]),
        ("Module1.vb", &["imports_statement", "imports_statement", "type_definition"]),
        ("Report.vb", &["imports_statement", "declaration"]),
        ("Service.vb", &["type_definition"]),
    ];

    #[test]
    fn valid_fixtures() {
        harness::check_valid("visual_basic", &VISUAL_BASIC, VALID);
    }

    /// The `End If` that the file lacks is a token with no bytes, so the `End
    /// Sub` and the `End Module` after it still close what they name.
    #[test]
    fn a_block_left_open_ends_with_the_one_around_it() {
        let result = harness::parse(&VISUAL_BASIC, &harness::read("malformed", "visual_basic_broken.vb"));
        assert!(result.complete);
        assert_eq!((result.root, result.errors), ("module", 0));
        assert_eq!(result.top, ["imports_statement", "type_definition"]);
    }

    #[test]
    fn an_error_stays_in_its_statement() {
        let result = harness::parse(&VISUAL_BASIC, b"Module A\n Sub B()\n  c = )\n  d(1)\n End Sub\nEnd Module\nImports E\n");
        assert!(result.complete && result.nested_errors > 0);
        assert_eq!(result.top, ["type_definition", "imports_statement"]);
    }

    #[test]
    #[ignore]
    fn dump_top_level_kinds() {
        harness::dump("visual_basic", &VISUAL_BASIC);
        harness::dump("malformed", &VISUAL_BASIC);
    }

    /// The tokens of `text` that are not blank.
    fn cut(text: &str) -> Vec<(Class, &str)> {
        let (mut cutter, mut at) = (Cutter::default(), 0);
        let mut tokens = Vec::new();
        while at < text.len() || cutter.owes() > 0 {
            let (class, end) = cutter.next(text.as_bytes(), at);
            if class != Class::Blank {
                tokens.push((class, &text[at..end]));
            }
            at = end;
        }
        tokens
    }

    fn classes(text: &str) -> Vec<Class> {
        cut(text).into_iter().map(|(class, _)| class).collect()
    }

    #[test]
    fn keywords_have_any_case() {
        use Class::*;
        assert_eq!(classes("dIm x As InTeGeR ' note\n"), [Modifier, Name, Keyword, Name, Comment, Newline]);
        assert_eq!(cut("[Dim] = 1\n")[0], (Name, "[Dim]"));
    }

    #[test]
    fn an_equals_sign_stores_only_once() {
        use Class::*;
        let found = classes("a = b = c\n");
        assert!(matches!(found[..], [Name, Assign, Name, Infix(_), Name, Newline]), "{found:?}");
    }

    #[test]
    fn an_if_with_a_value_on_its_line_has_no_block() {
        let opens = |text| classes(text).iter().filter(|class| **class == Class::Open(Bracket::Block)).count();
        assert_eq!(opens("If a Then b() Else c()\n"), 0);
        assert_eq!(opens("If a Then ' why\n b()\nEnd If\n"), 1);
    }

    #[test]
    fn blocks_and_brackets_left_open_close_with_no_bytes() {
        for text in ["Sub A()\n If b Then\n  c(1, {2\nEnd Sub\n", "Class A\n Sub B(", "x = f(Sub()\n g(1\n"] {
            let found = classes(text);
            let count = |wanted: fn(&Class) -> bool| found.iter().filter(|class| wanted(class)).count();
            let (opened, closed) = (count(|class| matches!(class, Class::Open(_))), count(|class| matches!(class, Class::Close(_))));
            assert_eq!(opened, closed, "{text:?}: {found:?}");
        }
    }

    #[test]
    fn a_line_goes_on_after_an_operator_and_before_a_closing_bracket() {
        let breaks = |text| classes(text).iter().filter(|class| **class == Class::Newline).count();
        assert_eq!(breaks("a = b +\n  c\n"), 1);
        assert_eq!(breaks("f(a,\n  b\n)\n"), 1);
        assert_eq!(breaks("a = b _\n  + c\n"), 1);
        assert_eq!(breaks("a = b\nc = d\n"), 2);
    }

    #[test]
    fn basic_dialect_constructs_parse_cleanly() {
        let src = br####"
namespace fb.demo
    type TNode field=1
        as TNode ptr prev, _
            next
    end type
    type handler_t as sub cdecl (byval sig as integer)
    #define MK(a) ( (a) _
                    shl 8 )
    declare function strcasecmp cdecl alias "strcasecmp" (byval as const zstring ptr) as long
    private sub Init() constructor
        dim as TNode ptr node = @this
        var x = node->next[0]
        x or= 1
        x or = 2
        /' nested /' block '/ comment '/
        select case as const x
        case 1
            print "ok";
            print #h,
            print using "###"; x, !"a\nb""c"
            ?"done"
        end select
        if open(f, for input, as #h) = 0 then
            put (0, 0), img, xor
        end if
    end sub
    public property TNode.Id() as integer
        property = 1
    end property
    operator TNode.cast() as string
        operator = "x"
    end operator
    function TNode.Work(byval p as any ptr ptr) as integer static
        return cast(integer, *p)
    end function
end namespace
"####;
        let result = harness::parse(&VISUAL_BASIC, src);
        assert!(result.complete);
        assert_eq!((result.root, result.errors, result.nested_errors), ("module", 0, 0));
    }

    #[test]
    fn xml_cdata_embedded_and_prolog_parse_cleanly() {
        let src = br####"
Module M
    Sub Run(items As Object, tag As String)
        Dim doc =
<compilation>
    <file><![CDATA[
        <Attr>
        Public Class C
            Sub F(x As Integer)
                If x < 1 AndAlso x > 0 Then
                End If
            End Sub
        End Class
    ]]></file>
</compilation>
        Dim nested =
            <items>
                <%= From it In items
                    Select <item><%= it.@name %></item>
                %>
            </items>
        Dim pi = <?xml-stylesheet type="text/xsl" href="style.xsl"?>
        Dim dyn = <<%= tag %> attr=<%= tag.Length > 0 %>/>
        Dim full =
            <?xml version="1.0"?>
            <!-- prolog comment -->
            <root><child/></root>
    End Sub
End Module
"####;
        let result = harness::parse(&VISUAL_BASIC, src);
        assert!(result.complete);
        assert_eq!((result.root, result.errors, result.nested_errors), ("module", 0, 0));
    }

    #[test]
    fn constructor_identifier_and_for_each_query_parse_cleanly() {
        let src = br####"
Class C
    Private constructor As Object
    Private destructor As Object
    Sub Run(items As Object)
        Dim constructor As Object = GetCtor()
        Dim destructor As Object = GetDtor()
        Debug.Assert(constructor IsNot Nothing)
        For Each item In From x In items
                         Where x > 0
                         Select x
            Debug.Assert(item > 0)
        Next
    End Sub
End Class
Type FbType
    Declare Constructor()
    Declare Destructor()
End Type
Constructor FbType()
End Constructor
Destructor FbType()
End Destructor
"####;
        let result = harness::parse(&VISUAL_BASIC, src);
        assert!(result.complete);
        assert_eq!((result.root, result.errors, result.nested_errors), ("module", 0, 0));
    }
}
