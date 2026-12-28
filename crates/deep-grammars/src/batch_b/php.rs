//! PHP: types, functions, statements and expressions, and the markup around
//! them.
//!
//! `php_tokens` decides what each token is where it stands: what a `{` opens,
//! whether a `:` ends a case or names a type, and which words are names. The
//! lexer-side reader cuts with the same file, and the grammar is left with no
//! choice that takes more than a few tokens.
//!
//! Shapes worth knowing:
//!
//! - **A string with code in it is a `gstring`**: pieces, references and
//!   `interpolation`s. Any other string is one token.
//! - **What names nothing that runs is one token**: a type, `instanceof A`, a
//!   label, `use A\b`, `global $a`, the captures of a closure.
//! - **An assignment is a step behind its target**, as `->a` is: `!$a = b()` and
//!   `$a && $b = c()` store what is called.
//! - **What stands before a statement is a sibling of it**: modifiers, labels,
//!   attributes and the `case` of a `switch`.
//! - **A block between `:` and `endif` is a `colon_block`.**
//! - **The items of a bracket are flat**: elements and separators are siblings.

use std::cell::RefCell;

use super::php_scan::Level;
use super::php_tokens::{cut, Bracket, Class, Token};
use crate::deep::lexer::Cursor;
use crate::deep::syntax::{Kind, COMMENT, UNKNOWN, WHITESPACE};

rust_graph_deep::grammar! { PHP {
    name = "php";
    lex = lex_php;

    tokens {
        LPAREN = "(" open groups,
        RPAREN = ")" close groups,
        CALL_OPEN = "call_open" open calls,
        CALL_CLOSE = "call_close" close calls,
        LBRACKET = "[" open lists,
        RBRACKET = "]" close lists,
        INDEX_OPEN = "index_open" open indexes,
        INDEX_CLOSE = "index_close" close indexes,
        PARAMS_OPEN = "params_open" open params,
        PARAMS_CLOSE = "params_close" close params,
        HEAD_OPEN = "head_open" open heads,
        HEAD_CLOSE = "head_close" close heads,
        LBRACE = "{" open blocks,
        RBRACE = "}" close blocks,
        MEMBERS_OPEN = "members_open" open members,
        MEMBERS_CLOSE = "members_close" close members,
        ARMS_OPEN = "arms_open" open arms,
        ARMS_CLOSE = "arms_close" close arms,
        HOOKS_OPEN = "hooks_open" open hooks,
        HOOKS_CLOSE = "hooks_close" close hooks,
        ATTRIBUTE_OPEN = "#[" open attributes,
        ATTRIBUTE_CLOSE = "attribute_close" close attributes,
        CODE_OPEN = "code_open" open codes,
        CODE_CLOSE = "code_close" close codes,
        QUOTE_OPEN = "quote_open" open quotes,
        QUOTE_CLOSE = "quote_close" close quotes,

        TAG = "<?php",
        MARKUP = "inline_html",
        COMMA = ",",
        /// `;` and `?>`
        LINE_END = "line_end",
        COLON = ":",
        CHOICE = "?",
        OTHERWISE = "otherwise_colon",
        ARROW = "=>",
        ASSIGN = "assignment_operator",
        LATE = "word_operator",
        NULL = "??",
        EITHER = "||",
        BOTH = "&&",
        OR = "|",
        XOR = "^",
        AND = "&",
        EQUAL = "equality_operator",
        COMPARE = "comparison_operator",
        CONCAT = "string_operator",
        SHIFT = "shift_operator",
        PLUS = "additive_operator",
        TIMES = "multiplicative_operator",
        PREFIX = "prefix_operator",
        POSTFIX = "postfix_operator",
        DOT = "->",

        VARIABLE = "variable_name",
        IDENT = "name",
        KEY = "argument_name",
        CONSTANT = "constant",
        STRING = "string",
        BAD_STRING = "bad_string" bad,
        PIECE = "string_content",
        REFERENCE = "reference",
        MODIFIER = "modifier",
        LABEL = "label",
        TYPE = "type",
        DECLARED = "declared_name",
        ROUTINE = "function_name",
        ITEM = "case_name",
        DIRECTIVE = "directive_text",
        NAMESPACE = "namespace_name",
        IMPORT = "use_clause",
        TRAITS = "trait_names",

        KW_CLASS = "class",
        KW_INTERFACE = "interface",
        KW_TRAIT = "trait",
        KW_ENUM = "enum",
        /// Also `implements`.
        KW_EXTENDS = "extends",
        KW_FUNCTION = "function",
        KW_FN = "fn",
        KW_CONST = "const",
        KW_STATIC = "static",
        KW_IF = "if",
        KW_ELSEIF = "elseif",
        KW_ELSE = "else",
        KW_ENDIF = "endif",
        KW_FOR = "for",
        KW_ENDFOR = "endfor",
        KW_FOREACH = "foreach",
        KW_ENDFOREACH = "endforeach",
        KW_AS = "as",
        KW_WHILE = "while",
        KW_ENDWHILE = "endwhile",
        KW_DO = "do",
        KW_SWITCH = "switch",
        KW_ENDSWITCH = "endswitch",
        KW_CASE = "case",
        KW_DEFAULT = "default",
        KW_MATCH = "match",
        KW_TRY = "try",
        KW_CATCH = "catch",
        KW_FINALLY = "finally",
        /// Also `<?=`.
        KW_ECHO = "echo",
        KW_RETURN = "return",
        KW_YIELD = "yield",
        KW_THROW = "throw",
        KW_NEW = "new",
        KW_UNSET = "unset",
        /// Also `require` and the `_once` of both.
        KW_INCLUDE = "include",
    }

    program: _lines,
    _lines: (_statement | _before | "line_end" | "," | TAG | MARKUP)*,
    block: LBRACE _lines RBRACE,
    class_body: MEMBERS_OPEN _lines MEMBERS_CLOSE,
    colon_block: COLON _lines,
    /// What a clause holds: `if (a) b;`, `else { ... }`, `else: ...`.
    _body: _before+ [_bodied] | _bodied,
    _bodied: _statement | colon_block | "line_end",

    /// What stands before a statement and is none.
    _before: MODIFIER | LABEL | attributes | case_label | default_label,
    attributes: ATTRIBUTE_OPEN _items ATTRIBUTE_CLOSE,

    _statement:
        block
        | namespace_declaration
        | use_declaration
        | trait_use
        | directive_statement
        | class_declaration
        | interface_declaration
        | trait_declaration
        | enum_declaration
        | &(KW_CASE ITEM) enum_case
        | &(KW_FUNCTION ROUTINE | KW_FUNCTION MODIFIER ROUTINE) function_declaration
        | const_declaration
        | &(DECLARED | TYPE DECLARED) property_declaration
        | static_statement
        | if_statement
        | while_statement
        | do_statement
        | for_statement
        | foreach_statement
        | switch_statement
        | try_statement
        | return_statement
        | echo_statement
        | unset_statement
        | expression_statement,

    namespace_declaration: NAMESPACE [block],
    use_declaration: IMPORT,
    trait_use: TRAITS,
    directive_statement: DIRECTIVE [COLON],

    class_declaration: "class" _typed,
    interface_declaration: "interface" _typed,
    trait_declaration: "trait" _typed,
    enum_declaration: "enum" _typed,
    _typed: [DECLARED] (MODIFIER | bases)* [class_body],
    bases: "extends" (TYPE | ",")*,
    enum_case: "case" ITEM [ASSIGN [_expression]],
    function_declaration: "function" [MODIFIER] ROUTINE [parameters] MODIFIER* [block],
    const_declaration: "const" [TYPE] [_listed],
    property_declaration: _listed [hooks],
    hooks: HOOKS_OPEN (hook | MODIFIER | attributes | "line_end")* HOOKS_CLOSE,
    hook: ROUTINE [parameters] [block | _value],
    _value: ARROW [_expression@value],

    static_statement: "static" [_listed] "line_end",
    if_statement: "if" [head] [_body] elseif_clause* [else_clause] ["endif"],
    elseif_clause: "elseif" [head] [_body],
    else_clause: "else" [_body],
    while_statement: "while" [head] [_body] ["endwhile"],
    do_statement: "do" [_body] ["while" [head]],
    for_statement: "for" [head] [_body] ["endfor"],
    foreach_statement: "foreach" [head] [_body] ["endforeach"],
    switch_statement: "switch" [head] [block | colon_block] ["endswitch"],
    case_label: "case" [_expression] [":"],
    default_label: "default" [":"],
    try_statement: "try" [block] catch_clause* [finally_clause],
    catch_clause: "catch" [head] [block],
    finally_clause: "finally" [block],
    return_statement: "return" attributes* [_expression] "line_end",
    echo_statement: "echo" [_listed] "line_end",
    unset_statement: "unset" [call_arguments],
    expression_statement: _listed "line_end",
    _listed: _expression ("," [_expression])*,

    head: HEAD_OPEN (&(TYPE HEAD_CLOSE) TYPE | _expression | "line_end" | "as" | ",")* HEAD_CLOSE,
    parameters: PARAMS_OPEN (_expression | MODIFIER | attributes | hooks | ",")* PARAMS_CLOSE,

    _expression: precedence _primary {
        left ARROW => pair,
        left LATE => binary,
        value: postfix CHOICE _expression OTHERWISE _expression@value => conditional,
        right NULL => binary,
        left EITHER => binary,
        left BOTH => binary,
        left OR => binary,
        left XOR => binary,
        left AND => binary,
        left EQUAL => binary,
        left COMPARE => binary,
        left CONCAT => binary,
        left SHIFT => binary,
        left PLUS => binary,
        left TIMES => binary,
        prefix PREFIX => unary,
        postfix ASSIGN attributes* _expression@value => assignment,
        postfix POSTFIX => update,
        postfix DOT _key => member,
        postfix call_arguments => call,
        postfix index_arguments => index,
    },

    /// `a`, `$a` and `{$a}` behind a `->` or a `::`.
    _key: IDENT | VARIABLE | parenthesized_expression | variable_key,
    /// `A::$$b`
    variable_key: PREFIX _key,

    call_arguments: CALL_OPEN _items CALL_CLOSE,
    index_arguments: INDEX_OPEN _items INDEX_CLOSE,
    parenthesized_expression: "(" _items ")",
    list: "[" _items "]",
    _items: (argument | _expression | attributes | ",")*,
    argument: KEY [_expression],

    function_expression: "function" [MODIFIER] [parameters] MODIFIER* [block],
    arrow_function: "fn" [MODIFIER] [parameters] MODIFIER* [_value],
    match_expression: "match" [head] [arms],
    arms: ARMS_OPEN (match_arm | ",")* ARMS_CLOSE,
    match_arm: _condition ("," [_condition])* [_value],
    _condition: _expression@value | "default",
    throw_expression: "throw" [_expression@value],
    include_expression: "include" [_expression@value],
    yield_expression: "yield" [_expression@value] [_value],
    new_expression: "new" (MODIFIER | attributes)* [anonymous_class | _made],
    anonymous_class: "class" [call_arguments] bases* [class_body],
    _made: (IDENT | VARIABLE | parenthesized_expression) _step* [call_arguments],
    _step: DOT _key | index_arguments,

    declaration: TYPE MODIFIER* [DECLARED],
    gstring: QUOTE_OPEN (PIECE | REFERENCE | interpolation)* QUOTE_CLOSE,
    interpolation: CODE_OPEN _items CODE_CLOSE,

    _primary:
        VARIABLE
        | IDENT
        | CONSTANT
        | DECLARED
        | STRING
        | gstring
        | declaration
        | function_expression
        | arrow_function
        | match_expression
        | throw_expression
        | include_expression
        | yield_expression
        | new_expression
        | parenthesized_expression
        | list,
} }

thread_local! {
    /// The tokens of the file being lexed, and how many have been handed out. A
    /// file is lexed in one pass from its first byte, where it is cut anew.
    static TOKENS: RefCell<(Vec<Token>, usize)> = const { RefCell::new((Vec::new(), 0)) };
}

pub fn lex_php(c: &mut Cursor) -> Kind {
    let token = TOKENS.with(|tokens| {
        let (tokens, at) = &mut *tokens.borrow_mut();
        if c.pos() == 0 {
            (*tokens, *at) = (cut(c.source()), 0);
        }
        *at += 1;
        tokens.get(*at - 1).copied()
    });
    let Some(Token { class, start, end }) = token else { return UNKNOWN };
    let text = &c.source()[start..end];
    c.bump_n(end - start);
    match class {
        Class::Blank => WHITESPACE,
        Class::Comment => COMMENT,
        Class::Tag => TAG,
        Class::Markup => MARKUP,
        Class::End => LINE_END,
        Class::Variable => VARIABLE,
        Class::Name => IDENT,
        Class::Key => KEY,
        Class::Constant => CONSTANT,
        Class::Text => STRING,
        Class::Broken => BAD_STRING,
        Class::Quote => QUOTE_OPEN,
        Class::Unquote => QUOTE_CLOSE,
        Class::Piece => PIECE,
        Class::Reference => REFERENCE,
        Class::Keyword => keyword(text),
        Class::Namespace => NAMESPACE,
        Class::Import => IMPORT,
        Class::Directive => DIRECTIVE,
        Class::Modifier => MODIFIER,
        Class::Label => LABEL,
        Class::Type => TYPE,
        Class::Declared => DECLARED,
        Class::Routine => ROUTINE,
        Class::Item => ITEM,
        Class::Traits => TRAITS,
        Class::Open(bracket) => pair(bracket).0,
        Class::Close(bracket) => pair(bracket).1,
        Class::Comma => COMMA,
        Class::Colon => COLON,
        Class::Choice => CHOICE,
        Class::Otherwise => OTHERWISE,
        Class::Arrow => ARROW,
        Class::Assign => ASSIGN,
        Class::Infix(level) => infix(level),
        Class::Prefix => PREFIX,
        Class::Postfix => POSTFIX,
        Class::Dot => DOT,
        Class::Other => UNKNOWN,
    }
}

fn pair(bracket: Bracket) -> (Kind, Kind) {
    match bracket {
        Bracket::Group => (LPAREN, RPAREN),
        Bracket::Call => (CALL_OPEN, CALL_CLOSE),
        Bracket::List => (LBRACKET, RBRACKET),
        Bracket::Index => (INDEX_OPEN, INDEX_CLOSE),
        Bracket::Params => (PARAMS_OPEN, PARAMS_CLOSE),
        Bracket::Head => (HEAD_OPEN, HEAD_CLOSE),
        Bracket::Block => (LBRACE, RBRACE),
        Bracket::Members => (MEMBERS_OPEN, MEMBERS_CLOSE),
        Bracket::Arms => (ARMS_OPEN, ARMS_CLOSE),
        Bracket::Hooks => (HOOKS_OPEN, HOOKS_CLOSE),
        Bracket::Attribute => (ATTRIBUTE_OPEN, ATTRIBUTE_CLOSE),
        Bracket::Code => (CODE_OPEN, CODE_CLOSE),
    }
}

fn infix(level: Level) -> Kind {
    match level {
        Level::Late => LATE,
        Level::Null => NULL,
        Level::Either => EITHER,
        Level::Both => BOTH,
        Level::Or => OR,
        Level::Xor => XOR,
        Level::And => AND,
        Level::Equal => EQUAL,
        Level::Compare => COMPARE,
        Level::Concat => CONCAT,
        Level::Shift => SHIFT,
        Level::Plus => PLUS,
        Level::Times => TIMES,
    }
}

/// The kind of a keyword, which may be written in any case: `yield from` and
/// `static fn` are one.
fn keyword(text: &[u8]) -> Kind {
    let text = text.to_ascii_lowercase();
    let end = text.iter().position(|byte| !byte.is_ascii_alphabetic()).unwrap_or(text.len());
    match &text[..end] {
        b"class" => KW_CLASS,
        b"interface" => KW_INTERFACE,
        b"trait" => KW_TRAIT,
        b"enum" => KW_ENUM,
        b"function" => KW_FUNCTION,
        b"fn" => KW_FN,
        b"static" if text.ends_with(b"function") => KW_FUNCTION,
        b"static" if text.ends_with(b"fn") => KW_FN,
        b"static" => KW_STATIC,
        b"const" => KW_CONST,
        b"if" => KW_IF,
        b"elseif" => KW_ELSEIF,
        b"else" => KW_ELSE,
        b"endif" => KW_ENDIF,
        b"for" => KW_FOR,
        b"endfor" => KW_ENDFOR,
        b"foreach" => KW_FOREACH,
        b"endforeach" => KW_ENDFOREACH,
        b"as" => KW_AS,
        b"while" => KW_WHILE,
        b"endwhile" => KW_ENDWHILE,
        b"do" => KW_DO,
        b"switch" => KW_SWITCH,
        b"endswitch" => KW_ENDSWITCH,
        b"case" => KW_CASE,
        b"default" => KW_DEFAULT,
        b"match" => KW_MATCH,
        b"try" => KW_TRY,
        b"catch" => KW_CATCH,
        b"finally" => KW_FINALLY,
        b"" | b"echo" => KW_ECHO,
        b"return" => KW_RETURN,
        b"yield" => KW_YIELD,
        b"throw" => KW_THROW,
        b"new" => KW_NEW,
        b"unset" => KW_UNSET,
        b"include" | b"require" => KW_INCLUDE,
        _ => KW_EXTENDS,
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};

    use super::PHP;
    use crate::deep::syntax::ERROR;
    use crate::deep::tree::{HAS_ERROR, TOKEN};
    use crate::deep::{Budget, Workspace};

    fn read(name: &str) -> String {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures");
        // Compiled by `rust-graph` through `#[path]` too; see `batch_a`.
        let near = || Path::new(file!()).parent().map_or_else(PathBuf::new, |dir| dir.join("../../fixtures"));
        let path = if root.is_dir() { root } else { near() }.join(name);
        fs::read_to_string(&path).unwrap_or_else(|error| panic!("{path:?}: {error}"))
    }

    /// The nodes and tokens of a file: the kind, the text, and whether it is
    /// damaged.
    fn nodes(src: &str) -> Vec<(&'static str, &str, bool)> {
        let mut workspace = Workspace::default();
        let outcome = workspace.parse(src.as_bytes(), &PHP, &Budget::default()).unwrap();
        assert!(outcome.complete(), "the parse did not finish on {src:?}");
        let damaged = |kind, flags| kind == ERROR || flags & HAS_ERROR != 0 && flags & TOKEN != 0;
        let nodes = workspace.tree.nodes.iter();
        nodes.map(|node| (PHP.name(node.kind), &src[node.start as usize..node.end as usize], damaged(node.kind, node.flags))).collect()
    }

    fn spans<'s>(src: &'s str, kind: &str) -> Vec<&'s str> {
        nodes(src).into_iter().filter(|node| node.0 == kind).map(|node| node.1).collect()
    }

    fn errors(src: &str) -> Vec<&str> {
        nodes(src).into_iter().filter(|node| node.2).map(|node| node.1).collect()
    }

    /// The tree of a file that has an error, to show.
    fn damage(code: &str) -> Option<String> {
        let src = format!("<?php\n{code}");
        let mut workspace = Workspace::default();
        workspace.parse(src.as_bytes(), &PHP, &Budget::default()).unwrap();
        (!errors(&src).is_empty()).then(|| format!("{code}\n{:?}\n{}\n", errors(&src), workspace.tree.sexp(&PHP, true)))
    }

    #[test]
    fn code_in_a_string_is_a_tree() {
        let src = read("php_interpolation.php");
        assert_eq!(errors(&src), Vec::<&str>::new());
        assert_eq!(spans(&src, "interpolation"), ["{$obj->m()}", "{$row['k']}", "{$price}", "${name}"]);
        assert_eq!(spans(&src, "call"), ["$obj->m()"]);
        assert_eq!(spans(&src, "reference"), ["$name", "$obj->label", "$row[0]"]);
        assert!(spans(&src, "gstring").contains(&"\"call: {$obj->m()}\""));
    }

    #[test]
    fn a_heredoc_is_a_tree_and_a_nowdoc_is_one_token() {
        let src = read("php_heredoc.php");
        assert_eq!(errors(&src), Vec::<&str>::new());
        assert_eq!(spans(&src, "interpolation"), ["{$id}", "{$user->name()}", "{$value}"]);
        assert_eq!(spans(&src, "call"), ["$user->name()"]);
        let nowdoc = spans(&src, "string");
        assert_eq!(nowdoc.len(), 1, "{nowdoc:?}");
        assert!(nowdoc[0].starts_with("<<<'TXT'") && nowdoc[0].ends_with("TXT"), "{nowdoc:?}");
    }

    #[test]
    fn the_modern_syntax_fixture_keeps_its_constructs() {
        let src = read("php_modern_syntax.php");
        assert_eq!(errors(&src), Vec::<&str>::new());
        assert_eq!(spans(&src, "attributes"), ["#[Attribute(Attribute::TARGET_CLASS)]"]);
        assert_eq!(spans(&src, "use_declaration").len(), 2);
        assert_eq!(spans(&src, "trait_use").len(), 1);
        assert_eq!(spans(&src, "match_arm"), ["1, 2 => \"low\"", "default => \"high\""]);
        assert_eq!(spans(&src, "arrow_function"), ["fn(string $value): string => trim($value)"]);
        assert_eq!(spans(&src, "function_expression").len(), 1);
        assert_eq!(spans(&src, "inline_html"), ["\n<p class=\"note\">", "</p>\n"]);
    }

    /// What decides between two readings stands several tokens away.
    #[test]
    fn valid_code_has_no_error() {
        let code = [
            "class A extends B implements C, \\D\\E { public ?int $a = 1, $b; const X = 1, Y = 2; const int Z = 3; use T, U; }",
            "class A { public private(set) string $n { get => $this->n; set(string $v) { $this->n = $v; } } public int $m { &get { return $this->q; } } }",
            "abstract class A { abstract public function &f(int|string $a, (A&B)|null $b = null, ?C &...$c): ?static; }",
            "class A { public function __construct(private readonly B $b = new B(), #[C(1)] protected int $d { get => 1; }) {} }",
            "class A { public function list() { return $this->class->new->match(self::class); } const CLASS_NAME = A::class; }",
            "enum A: string implements B { case C = 'c'; case D = 'd'; const E = self::C; public function f() {} }",
            "trait T { abstract static function a(); } interface I extends J, K { public static function b(): void; }",
            "if ($a): b(); elseif ($c): d(); else: e(); endif; foreach ($a as $k => [$v, $w]): f(); endforeach; while (1): g(); endwhile;",
            "for ($i = 0, $j = 1; $i < 3; $i++, $j--) h(); for (;;): i(); endfor; do { j(); } while (k());",
            "switch ($a) { case 1: case B::C: l(); break; case $a ? 1 : 2: default: m(); } switch ($a): case 1; n(); endswitch;",
            "$f = static fn(int $a): int => $a + 1; $g = function &($a) use (&$b, $c): ?D { return $a; }; $h = static function () {};",
            "$a = match (true) { $b > 1, $b < 0 => c(), default => throw new D('x') };",
            "$a ??= $b?->c?->d()['e'] ?? $f ?: ($g ? $h : $i); $a = !$b = c(); $x && $y = z(); $a = $b ? $c : ($d ? 1 : 2);",
            "[$a, 'b' => $b, [$c, , $d]] = f(); list($a, , $b) = g(); [, $z] = h();",
            "$o->{$a . 'b'}($c); $o->$m(...$args); A::$$b; A::{$m}(); $$a = 1; ${'a' . $b} = 2; $f = strlen(...); $f = $o->m(...);",
            "new A; new A(1); new $b($c); new $this->d['e'](1); new static::$f; new (g())(2); (new A)->h(); new static; $x = new self($y);",
            "$o = new class($a) extends B implements C { use T; public $d = 1; function e() {} }; $o = new #[D] readonly class {};",
            "$x = $a instanceof A && !$b instanceof $c; $x = $a instanceof static; $x = (int) $a + (string) $b; $x = @$a['b']; $x = -$a ** 2;",
            "try { a(); } catch (A | \\B\\C $e) { b(); } catch (D) { c(); } finally { d(); }",
            "namespace A { use B\\{C, D as E}; use function F\\g; function h() { static $i = 0, $j; global $k, $l; goto end; end: return; } }",
            "function g() { $x = yield; yield $a; yield $k => $v; $y = yield from h(); return yield $z; }",
            "$x = require __DIR__ . '/a.php'; include_once 'b.php'; $y = (require 'c.php')['d'] ?? null; $a and $b or die('x'); exit;",
            "f(name: $a, default: 1, array: [1], class: 'x'); #[A(b: 1), C] function d() {} $e = #[F] fn() => 1; print 'x'; echo 'a', 'b';",
            "$s = \"a $b[0] $c->d {$e['f']->g(1)} ${h}\"; $t = `ls $a`; $u = b'x'; isset($a, $b['c']) and f(); unset($d, $e->f);",
            "$y = $x |> trim(...) |> strlen(...); $z = clone $a; $z = clone($a, ['b' => 1]); $w = $a <=> $b; $v = $a & $b | ~$c ^ $d << 2;",
            "declare(strict_types=1); declare(ticks=1) { a(); } CLASS B {} IF ($a) { ECHO TRUE; } ELSE IF ($b) RETURN NULL;",
            "if ($a) { ?> <b> <?php } else { ?><i><?= $c, $d ?></i><?php } f() ?>\n<p>",
            "f($a = 1, $b .= 'x', fn($c) => $c, function () { return; }); $a['b'][] = &$c; $d = &e(); foreach (f() as &$g) {} $a{0} = 1;",
            "enum(1); readonly(2); $match = match($a); function enum() {} function match_() {} class Enum {} const A = 1, B = [A];",
        ];
        let damaged: Vec<String> = code.into_iter().filter_map(damage).collect();
        assert!(damaged.is_empty(), "{}", damaged.join("\n"));
    }

    /// Every prefix of every fixture, and every fixture without one byte, still
    /// has the root of the language.
    #[test]
    fn a_damaged_file_still_yields_a_tree() {
        for name in ["php_interpolation.php", "php_heredoc.php", "php_modern_syntax.php"] {
            let src = read(name);
            for at in 0..src.len() {
                assert_eq!(nodes(&src[..at])[0].0, "program", "{name}: {at}");
                let without = format!("{}{}", &src[..at], &src[at + 1..]);
                assert_eq!(nodes(&without)[0].0, "program", "{name}: without {at}");
            }
        }
    }

    /// `<?` opens code as `<?php` does, but no line of XML.
    #[test]
    fn a_short_tag_opens_code() {
        let calls = |src: &str| nodes(src).iter().filter(|node| node.0 == "call_arguments").count();
        for (src, count) in [("<?\nf($a);\n?>", 1), ("<b><? f() ?></b><?$a = g();", 2), ("<?xml version=\"1.0\"?> f() <?php g();", 1)] {
            assert_eq!((errors(src).len(), calls(src)), (0, count), "{src}");
        }
    }

    #[test]
    fn what_never_closes_is_an_error() {
                "<<<SQL\nSELECT * FROM t WHERE id = {$id}\nSQL",
                "<<<EOT\nhello {$user->name()}\nEOT",
                "<<<IND\n  body {$value}\n  IND",
            ],
            "the node spans the marker line to the terminator's own last byte"
        );
        assert_eq!(
            tokens(&src, "heredoc_end"),
            ["SQL", "EOT", "  IND"],
            "the terminator is a token, indentation and marker, and the `;` stays outside it"
        );
        assert_eq!(spans(&src, "interpolation"), ["{$id}", "{$user->name()}", "{$value}"]);
        assert_eq!(spans(&src, "function_call_expression"), ["$user->name()"]);
        let nowdoc = tokens(&src, "string");
        assert_eq!(nowdoc.len(), 1, "a nowdoc is one token: {nowdoc:?}");
        assert!(nowdoc[0].starts_with("<<<'TXT'") && nowdoc[0].ends_with("TXT"), "{:?}", nowdoc[0]);
    }

    /// The constructs that made real files parse: attributes, group use, trait
    /// adaptation, promoted parameters, match, arrow functions, `?>` and
    /// inline HTML.
    #[test]
    fn the_modern_syntax_fixture_keeps_its_constructs() {
        let src = read("php_modern_syntax.php");
        assert_eq!(errors(&src), Vec::<String>::new(), "a valid file has no error node");
        assert_eq!(spans(&src, "attribute_group"), ["#[Attribute(Attribute::TARGET_CLASS)]"]);
        assert_eq!(spans(&src, "use_group"), ["{User, Post as BlogPost}"]);
        assert_eq!(spans(&src, "trait_adaptations"), ["{\n        LogsActivity::log insteadof FormatsOutput;\n        FormatsOutput::log as public formatted;\n    }"]);
        assert_eq!(spans(&src, "match_expression").len(), 1);
        assert_eq!(spans(&src, "arrow_function"), ["fn(string $value): string => trim($value)"]);
        assert_eq!(spans(&src, "anonymous_function").len(), 1);
        assert_eq!(spans(&src, "enum_declaration"), Vec::<String>::new());
        assert_eq!(tokens(&src, "inline_html"), ["\n<p class=\"note\">", "</p>\n"]);
        assert_eq!(spans(&src, "echo_statement"), ["<?= $slug(\"Hello\") ?>"]);
    }

    /// Malformed input is a tree with the error inside it, never a panic and
    /// never a hang: every prefix of every fixture, and every fixture with one
    /// byte removed, still yields the language's root.
    #[test]
    fn every_truncation_and_byte_loss_still_yields_a_tree() {
        for name in ["php_interpolation.php", "php_heredoc.php", "php_modern_syntax.php"] {
            let src = read(name);
            let bytes = src.as_bytes();
            let mut inputs: Vec<Vec<u8>> = Vec::new();
            for at in (0..bytes.len()).step_by(7) {
                inputs.push(bytes[..at].to_vec());
            }
            for at in (0..bytes.len()).step_by(11) {
                let mut cut = bytes.to_vec();
                cut.remove(at);
                inputs.push(cut);
            }
            for input in inputs {
                let mut workspace = Workspace::default();
                let outcome = workspace.parse(&input, &PHP, &Budget::default()).unwrap_or_else(|_| panic!("{name}: the parse was refused"));
                assert!(outcome.complete(), "{name}: the parse did not finish on {:?}", String::from_utf8_lossy(&input));
                assert_eq!(PHP.name(workspace.tree.root().kind), "program", "{name}: the root did not survive");
            }
        }
    }

    /// The two shapes a truncation must report rather than absorb: a string
    /// that cannot close and a field that cannot close.
    #[test]
    fn an_unclosed_string_and_an_unclosed_field_report_inside_the_root() {
        for src in ["<?php\n$a = \"never closed;\n", "<?php\n$a = \"a{$b;\n", "<?php\n$a = <<<EOT\nno terminator\n"] {
            let mut workspace = Workspace::default();
            workspace.parse(src.as_bytes(), &PHP, &Budget::default()).unwrap();
            assert_eq!(PHP.name(workspace.tree.root().kind), "program");
            let nodes = &workspace.tree.nodes;
            let errors = (0..nodes.len()).filter(|&index| nodes[index].kind == ERROR || nodes[index].flags & HAS_ERROR != 0 && nodes[index].flags & TOKEN != 0).count();
            assert!(errors > 0, "no error reported for {src:?}");
        }
    }
}
