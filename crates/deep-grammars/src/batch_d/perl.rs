//! Perl: packages, subroutines, statements, and expressions with the precedence
//! table of the language.
//!
//! `perl_tokens` decides what each token is where it stands: whether `/` divides
//! or starts a pattern, what a `{` opens, and whether a function takes what
//! follows it. The lexer-side reader cuts with the same file, and the grammar is
//! left with no choice that takes more than one token.
//!
//! Shapes worth knowing:
//!
//! - **What commas hold together is a `list`**, also when it holds one value.
//!   `or` and `and` stand between lists, as they bind looser than a comma.
//! - **Two values may follow each other** in a list: `print $file "a"`,
//!   `map { ... } @a`.
//! - **A function without brackets is a `list_call`** and takes all that follows,
//!   or a `unary` and takes one value.
//! - **A text is one token** with its delimiters, a pattern and `s/a/b/` too. The
//!   code in it is read by whoever wants it. The lines of a here-document are
//!   trivia.
//! - **`print "a" if $b` is one `expression_statement`** with both lists.

use std::cell::RefCell;

use super::perl_scan::Level;
use super::perl_tokens::{cut, Bracket, Class, Token};
use crate::deep::lexer::Cursor;
use crate::deep::syntax::{Kind, COMMENT, UNKNOWN, WHITESPACE};

rust_graph_deep::grammar! { PERL {
    name = "perl";
    lex = lex_perl;

    tokens {
        LPAREN = "(" open groups,
        RPAREN = ")" close groups,
        CALL_OPEN = "call_open" open calls,
        CALL_CLOSE = "call_close" close calls,
        PARAMS_OPEN = "params_open" open params,
        PARAMS_CLOSE = "params_close" close params,
        LBRACKET = "[" open arrays,
        RBRACKET = "]" close arrays,
        HASH_OPEN = "hash_open" open hashes,
        HASH_CLOSE = "hash_close" close hashes,
        INDEX_OPEN = "index_open" open indexes,
        INDEX_CLOSE = "index_close" close indexes,
        FIELD_OPEN = "field_open" open fields,
        FIELD_CLOSE = "field_close" close fields,
        LBRACE = "{" open blocks,
        RBRACE = "}" close blocks,
        DEREF_OPEN = "deref_open" open derefs,
        DEREF_CLOSE = "deref_close" close derefs,

        COMMA = ",",
        SEMI = ";",
        ARROW = "->",
        CHOICE = "?",
        OTHERWISE = ":",
        ASSIGN = "assignment_operator",
        OR = "or",
        AND = "and",
        RANGE = "range_operator",
        EITHER = "either_operator",
        BOTH = "both_operator",
        BITS = "bit_operator",
        EQUAL = "equality_operator",
        COMPARE = "comparison_operator",
        SHIFT = "shift_operator",
        PLUS = "additive_operator",
        TIMES = "multiplicative_operator",
        BIND = "binding_operator",
        POWER = "power_operator",
        PREFIX = "prefix_operator",
        POSTFIX = "postfix_operator",
        CAST = "cast",
        EVERY = "postfix_dereference",

        NAME = "variable",
        DECLARED = "declared_variable",
        GLOB = "glob",
        CONSTANT = "constant",
        KEY = "key",
        STRING = "string",
        BAD_STRING = "bad_string" bad,
        OWNER = "class_name",
        BARE = "bareword",
        CALLED = "function_name",
        UNARY_NAME = "unary_function",
        LIST_NAME = "list_function",
        INDIRECT = "indirect_method",
        METHOD = "method_name",
        SENT = "called_method_name",
        REQUIRE = "require",
        MODULE = "module_name",
        TITLE = "package_name",
        ROUTINE = "subroutine_name",
        MODIFIER = "modifier",
        LABEL = "label",

        KW_PACKAGE = "package",
        KW_USE = "use",
        KW_SUB = "sub",
        KW_MY = "my",
        KW_IF = "if",
        KW_ELSIF = "elsif",
        KW_ELSE = "else",
        KW_WHILE = "while",
        KW_FOR = "for",
        KW_CONTINUE = "continue",
        KW_PHASE = "phase",
        KW_TRY = "try",
        KW_CATCH = "catch",
        KW_FINALLY = "finally",
        KW_RETURN = "return",
        KW_NOT = "not",
        KW_DO = "do",
        KW_EVAL = "eval",
        /// `my` in a value, `if` after one, and a `sub` that is one.
        MY_VALUE = "my_value",
        TAIL = "statement_modifier",
        SUB_VALUE = "sub_value",
    }

    program: _lines,
    _lines: (_statement | LABEL | ";")*,
    block: LBRACE _lines RBRACE,

    _statement:
        package_statement
        | use_statement
        | sub_definition
        | my_declaration
        | if_statement
        | while_statement
        | for_statement
        | phase_block
        | try_statement
        | expression_statement,

    package_statement: "package" [TITLE] [CONSTANT] MODIFIER* [block],
    use_statement: "use" [MODULE] [_values],
    sub_definition: "sub" [ROUTINE] _signature* [block],
    _signature: MODIFIER | parameters,
    parameters: PARAMS_OPEN _items PARAMS_CLOSE,
    my_declaration: "my" [MODIFIER] _modified,
    if_statement: "if" [group] [block] elsif_clause* [else_clause],
    elsif_clause: "elsif" [group] [block],
    else_clause: "else" [block],
    while_statement: "while" [group] [block] [continue_clause],
    continue_clause: "continue" [block],
    for_statement: "for" [MY_VALUE] [MODIFIER] [NAME | DECLARED] group* [block] [continue_clause],
    phase_block: "phase" [block],
    try_statement: "try" [block] (catch_clause | finally_clause)*,
    catch_clause: "catch" [group] [block],
    finally_clause: "finally" [block],
    expression_statement: _modified,
    _modified: _values (TAIL [_values])*,

    _values: precedence list {
        left OR => logical,
        left AND => logical,
    },
    list: _expression ("," | _expression)*,
    _items: (_values | "," | ";")*,

    _expression: precedence _primary {
        value: right ASSIGN => assignment,
        choice: postfix CHOICE _expression OTHERWISE _expression@choice => conditional,
        left RANGE => binary,
        left EITHER => binary,
        left BOTH => binary,
        left BITS => binary,
        left EQUAL => binary,
        left COMPARE => binary,
        prefix UNARY_NAME => unary_call,
        left SHIFT => binary,
        left PLUS => binary,
        left TIMES => binary,
        left BIND => binding,
        prefix PREFIX => unary,
        right POWER => binary,
        prefix MY_VALUE => declaration,
        postfix POSTFIX => suffixed,
        postfix ARROW _sent => member,
        postfix EVERY => dereferenced,
        postfix call_arguments => call,
        postfix index_arguments => element,
        postfix field_arguments => element,
    },

    _sent: METHOD | SENT | NAME | dereference | BARE,
    call_arguments: CALL_OPEN _items CALL_CLOSE,
    index_arguments: INDEX_OPEN _items INDEX_CLOSE,
    field_arguments: FIELD_OPEN _items FIELD_CLOSE,

    group: "(" _items ")",
    array: "[" _items "]",
    hash: HASH_OPEN _items HASH_CLOSE,
    dereference: CAST [_referent],
    _referent: NAME | DECLARED | dereference | dereferenced_block,
    dereferenced_block: DEREF_OPEN _lines DEREF_CLOSE,
    anonymous_sub: SUB_VALUE _signature* [block],
    do_block: "do" [block],
    eval_block: "eval" [block],
    list_call: LIST_NAME [list],
    return_expression: "return" [list],
    negation: "not" [list],
    indirect_call: INDIRECT [_made],
    _made: OWNER | BARE | list_call | called_class,
    called_class: (CALLED | NAME | DECLARED) [call_arguments],

    _primary:
        NAME
        | DECLARED
        | GLOB
        | CONSTANT
        | KEY
        | STRING
        | BAD_STRING
        | OWNER
        | BARE
        | CALLED
        | REQUIRE
        | MODIFIER
        | group
        | array
        | hash
        | block
        | dereference
        | anonymous_sub
        | do_block
        | eval_block
        | list_call
        | return_expression
        | negation
        | indirect_call,
} }

thread_local! {
    /// The tokens of the file being lexed, and how many have been handed out. A
    /// file is lexed in one pass from its first byte, where it is cut anew.
    static TOKENS: RefCell<(Vec<Token>, usize)> = const { RefCell::new((Vec::new(), 0)) };
}

pub fn lex_perl(c: &mut Cursor) -> Kind {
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
        Class::Comment | Class::Body => COMMENT,
        Class::Name => NAME,
        Class::Declared => DECLARED,
        Class::Glob => GLOB,
        Class::Cast => CAST,
        Class::Constant => CONSTANT,
        Class::Key => KEY,
        Class::Text => STRING,
        Class::Broken => BAD_STRING,
        Class::Owner => OWNER,
        Class::Bare => BARE,
        Class::Called => CALLED,
        Class::Unary => UNARY_NAME,
        Class::List => LIST_NAME,
        Class::Indirect => INDIRECT,
        Class::Method => METHOD,
        Class::Sent => SENT,
        Class::Every => EVERY,
        Class::Keyword => keyword(text),
        Class::Tail => TAIL,
        Class::My => MY_VALUE,
        Class::Return => KW_RETURN,
        Class::Not => KW_NOT,
        Class::Closure => SUB_VALUE,
        Class::Do => KW_DO,
        Class::Eval => KW_EVAL,
        Class::Require => REQUIRE,
        Class::Module => MODULE,
        Class::Title => TITLE,
        Class::Routine => ROUTINE,
        Class::Modifier => MODIFIER,
        Class::Label => LABEL,
        Class::Open(bracket) => pair(bracket).0,
        Class::Close(bracket) => pair(bracket).1,
        Class::Comma => COMMA,
        Class::Semi => SEMI,
        Class::Arrow => ARROW,
        Class::Assign => ASSIGN,
        Class::Infix(level) => infix(level),
        Class::Prefix => PREFIX,
        Class::Postfix => POSTFIX,
        Class::Choice => CHOICE,
        Class::Otherwise => OTHERWISE,
        Class::Other => UNKNOWN,
    }
}

fn pair(bracket: Bracket) -> (Kind, Kind) {
    match bracket {
        Bracket::Group => (LPAREN, RPAREN),
        Bracket::Call => (CALL_OPEN, CALL_CLOSE),
        Bracket::Params => (PARAMS_OPEN, PARAMS_CLOSE),
        Bracket::List => (LBRACKET, RBRACKET),
        Bracket::Hash => (HASH_OPEN, HASH_CLOSE),
        Bracket::Index => (INDEX_OPEN, INDEX_CLOSE),
        Bracket::Field => (FIELD_OPEN, FIELD_CLOSE),
        Bracket::Block => (LBRACE, RBRACE),
        Bracket::Deref => (DEREF_OPEN, DEREF_CLOSE),
    }
}

fn infix(level: Level) -> Kind {
    match level {
        Level::Or => OR,
        Level::And => AND,
        Level::Range => RANGE,
        Level::Either => EITHER,
        Level::Both => BOTH,
        Level::Bits => BITS,
        Level::Equal => EQUAL,
        Level::Compare => COMPARE,
        Level::Shift => SHIFT,
        Level::Plus => PLUS,
        Level::Times => TIMES,
        Level::Bind => BIND,
        Level::Power => POWER,
    }
}

fn keyword(text: &[u8]) -> Kind {
    match text {
        b"package" | b"class" => KW_PACKAGE,
        b"use" | b"no" => KW_USE,
        b"my" | b"our" | b"local" | b"state" | b"field" => KW_MY,
        b"if" | b"unless" => KW_IF,
        b"elsif" => KW_ELSIF,
        b"else" => KW_ELSE,
        b"while" | b"until" => KW_WHILE,
        b"for" | b"foreach" => KW_FOR,
        b"continue" => KW_CONTINUE,
        b"try" => KW_TRY,
        b"catch" => KW_CATCH,
        b"finally" => KW_FINALLY,
        b"BEGIN" | b"END" | b"INIT" | b"CHECK" | b"UNITCHECK" | b"ADJUST" | b"defer" => KW_PHASE,
        _ => KW_SUB,
    }
}

#[cfg(test)]
mod tests {
    use super::PERL;
    use crate::deep::syntax::ERROR;
    use crate::deep::{Budget, Workspace};

    fn parse(source: &str) -> String {
        let mut workspace = Workspace::default();
        workspace.parse(source.as_bytes(), &PERL, &Budget::default()).expect("input too large");
        let errors = workspace.tree.nodes.iter().filter(|node| node.kind == ERROR).count();
        assert_eq!(errors, 0, "{source}\n{}", workspace.tree.sexp(&PERL, true));
        workspace.tree.sexp(&PERL, false)
    }

    #[test]
    fn a_function_takes_what_follows_it() {
        for source in [
            "print STDERR \"a\", $b if $c;",
            "my @a = map { $_ => 1 } grep { !$b{$_} } sort by_name @c;",
            "open my $file, '<', $path or die \"no $path: $!\";",
            "return unless defined $a && ref $b eq 'HASH';",
            "print {$out} $a / 2, split /,/, $b;",
        ] {
            parse(source);
        }
    }

    #[test]
    fn statements_and_their_blocks() {
        for source in [
            "package A::B 1.2; use parent -norequire, 'C'; sub f($$) { my ($a, $b) = @_; 1 }",
            "sub g ($a, $b = 2, @) { LINE: while (<$a>) { next LINE if /^#/ } continue { $b++ } }",
            "for (my $i = 0; $i < 3; $i++) { f($i) } for my $k (sort keys %$h) { delete $h->{$k} }",
            "if ($a) { 1 } elsif ($b) { 2 } else { 3 }\n=pod\n\nnot { code\n\n=cut\ntry { f() } catch ($e) { g($e) }",
            "BEGIN { *f = sub { 1 } } my $x = do { local $/; <$in> }; eval { f(); 1 } or warn $@;",
        ] {
            parse(source);
        }
    }

    #[test]
    fn a_here_document_leaves_its_line_whole() {
        let tree = parse("f(<<A, <<~'B')->g;\n}{ $x\nA\n  )(\n  B\nh();\n");
        assert_eq!(tree.matches("expression_statement").count(), 2, "{tree}");
    }

    #[test]
    fn references_are_followed_from_the_inside() {
        for source in ["@$a[1], @{$a->{b}}{qw(c d)}, $$a{b}[0], $#{$a}, $#$a;", "$a->@*, $a->{b}->%*, &$a(1), &{$a->[0]}(2), \\&f;"] {
            parse(source);
        }
    }
}
