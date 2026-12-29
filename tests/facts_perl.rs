//! Perl facts: what the line reader and the CST write for the same source,
//! and that the audit finds nothing the CST lost.
//!
//! Run with `cargo test --features "deep parser" --test facts_perl`.
#![cfg(all(feature = "deep", feature = "parser"))]

use std::process::Command;

/// The rows of the graph of one file, read by `reader`. The default reader
/// compares both and falls back to the lines if the tree lost a fact.
fn build(name: &str, body: &str, reader: Option<&str>) -> String {
    let folder = format!("rg-perl-{}-{name}{}", std::process::id(), reader.unwrap_or("--both"));
    let dir = std::env::temp_dir().join(folder);
    std::fs::create_dir_all(&dir).expect("a temporary directory");
    std::fs::write(dir.join("a.pl"), body).expect("the sample is written");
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

/// The CST reader is chosen for `body`, both readers write `facts`, and
/// neither writes one of `absent`.
#[track_caller]
fn both(name: &str, body: &str, facts: &[&str], absent: &[&str]) {
    let audited = build(name, body, None);
    assert!(audited.contains(r#""fallbacks":0"#), "{name} falls back:\n{audited}");
    for reader in ["--lexer", "--deep"] {
        let graph = build(name, body, Some(reader));
        for fact in facts {
            assert!(graph.contains(fact), "{reader} writes no {fact} in:\n{graph}");
        }
        for fact in absent {
            assert!(!graph.contains(fact), "{reader} writes {fact} in:\n{graph}");
        }
    }
}

#[test]
fn a_package_owns_its_functions_and_their_objects() {
    let body = r##"package Shop::Cart;
use strict;
use parent -norequire, 'Shop::Base';
use List::Util qw(sum first);
use constant { LIMIT => 5, ROOT => join('/', base()) };
our @ISA = ('Shop::Old');
sub new {
    my ($class, %args) = @_;
    my $self = $class->SUPER::new(%args);
    $self->{till} = Shop::Till->new(name => $args{name});
    return bless $self, $class;
}
sub add {
    my $self = shift;
    my $item = shift || 'none';
    push @{ $self->{items} }, clean($item);
    $self->{till}->ring($item, LIMIT);
    $_[0]->unknown;
}
sub clean { return lc $_[0] }
package Shop::Till;
sub new { bless {}, shift }
sub ring { shift->count(@_) }
sub count { my ($self, $n) = @_; $n }
package main;
my $cart = new Shop::Cart(name => $ARGV[0]);
$cart->add(shift);
Shop::Cart::clean('A');
"##;
    let facts = [
        r#""bases":["Shop.Base","Shop.Old"]"#,
        r#""module":"List.Util","name":"first","alias":"first""#,
        r#""a.pl:Shop.Cart.ROOT","events":[["r",5,["c",0,0,[0,["c",1,0,[]]]]]]"#,
        r#"["a",9,["self"],["c",0,["n","class"],[["n","args"]]],0],["a",10,["self.till"],["c",1,["n","Shop.Till"],[["n","args.name"]]],0]"#,
        r#"["Shop.Till.new",10,"a.pl:Shop.Till.new",null,1]"#,
        r#""kind":"function","lang":"PL","params":["self","item","_"]"#,
        r#"["clean",16,"a.pl:Shop.Cart.clean",null,0],["self.till.ring",17,"a.pl:Shop.Till.ring",null,0],["LIMIT",17,"a.pl:Shop.Cart.LIMIT",null,0],[".unknown",18,null,null,0]"#,
        r#"["self.count",23,"a.pl:Shop.Till.count",null,0]"#,
        r#"["Shop.Cart.new",26,"a.pl:Shop.Cart.new",null,1],["cart.add",27,"a.pl:Shop.Cart.add",null,0],["Shop.Cart.clean",28,"a.pl:Shop.Cart.clean",null,0]"#,
    ];
    both("package", body, &facts, &[r#""module":"-norequire""#, r#""module":"qw"#]);
}

#[test]
fn a_condition_a_loop_and_a_modifier_open_blocks() {
    let body = r##"sub load {
    my ($path, $log) = @_;
    open my $in, '<', $path or die "no $path: $!";
    while (my $row = <$in>) {
        chomp $row;
        next unless length $row;
        note($row) if $log;
    }
    while (<$in>) { print }
    foreach my $n (1 .. 3) { step($n) }
    for (my $i = 0; $i < 3; $i++) { step($i) }
    my $first = shift || start();
    eval { risky($path); 1 } or do { warn $@ };
    unless ($log) { quiet() } elsif ($path) { loud($path) } else { none() }
    return wantarray ? all($path) : one();
}
"##;
    let facts = [
        r#"["a",3,["in"],["c",0,0,[0,["n","path"]]],0],["x",3,["m",[["n","in"],["c",1,0,[["m",[["n","path"],["n","$!"]]]]]]]]"#,
        r#"["a",4,["row"],["c",2,0,[["n","in"]]],0],["b"],["x",5,["c",3,0,[["n","row"]]]],["x",6,["c",4,0,[["n","row"]]]],["b"],["j"],["x",7,["n","log"]],["b"],["x",7,["c",5,0,[["n","row"]]]],["j"],["j"]"#,
        r#"["a",9,["$_"],["c",6,0,[["n","in"]]],0],["b"],["x",9,["c",7,0,[["n","$_"]]]],["j"]"#,
        r#"["a",10,["n"],0,0],["b"],["x",10,["c",8,0,[["n","n"]]]],["j"],["a",11,["i"],0,0]"#,
        r#"["a",12,["first"],["m",[["n","_"],["c",10,0,[]]]],0],["b"],["x",13,["c",11,0,[["n","path"]]]],["j"],["b"],["x",13,["c",12,0,[["n","$@"]]]],["j"]"#,
        r#"["x",14,["n","log"]],["b"],["x",14,["c",13,0,[]]],["e"],["x",14,["n","path"]],["x",14,["c",14,0,[["n","path"]]]],["e"],["f"],["x",14,["c",15,0,[]]],["j"]"#,
        r#"["r",15,["m",[["c",16,0,[["n","path"]]],["c",17,0,[]]]]]"#,
    ];
    both("statements", body, &facts, &[r#"["unless""#, r#"["or""#, r#"["do""#, r#"["wantarray""#]);
}

#[test]
fn a_text_a_pattern_and_a_document_are_not_code() {
    let body = r##"=head1 NAME

page - call render($x), or wait(it)

=cut

sub page {
    my ($self, $name) = @_;
    print <<"END", foot($name);
usage: $name (see "help") @{[ inner($name) ]}
  { call(me) %d
END
    my $half = size($name) / 2; my $rest = $name / 3;
    (my $key = $name) =~ s/([a-z])\/(x)/upper($1) . 'b(c)'/gex;
    $key =~ tr/a-z//cd; $key =~ s/_//e;
    my @w = (qw{a(b) c}, q(it's (here)), $key =~ m{^"(\w+)"$}, 'no $name()');
    # comment(self);
    return "$name->{id}: $w[0] \$key user\@host";
}
__END__
sub gone { never(1) }
"##;
    let facts = [
        r#"["x",9,["c",0,0,[["m",[["n","name"],["c",1,0,[["n","name"]]]]],["c",2,0,[["n","name"]]]]]]"#,
        r#"["a",13,["half"],["c",3,0,[["n","name"]]],0],["a",13,["rest"],["n","name"],0]"#,
        r#"["a",14,["key"],["n","name"],0],["a",14,["key"],["c",4,0,[["n","$1"]]],1],["a",15,["key"],0,1],["a",15,["key"],0,1],["a",16,["w"],["n","key"],0]"#,
        r#"["r",18,["m",[["n","name.id"],["n","w"]]]]"#,
        r#""calls":[["print",9,null,null,0],["inner",10,null,null,0],["foot",9,null,null,0],["size",13,null,null,0],["upper",14,null,null,0]]"#,
    ];
    both("text", body, &facts, &[r#"["render""#, r#"["call""#, r#"["it""#, r#"["comment""#, r#"["never""#, r#""name":"gone""#]);
}

#[test]
fn a_block_binds_the_topic_and_a_reference_is_followed() {
    let body = r##"sub each_of(&@) { my $code = shift; map { $code->($_) } @_ }
sub names {
    my ($self, @rows) = @_;
    my @out = map { trim($_->{name}) } grep { $_->ok } @rows;
    my %by = map { $_ => 1 } @out;
    my @last = sort { $a <=> $b } keys %by;
    my %jump = (go => \&trim, stop => sub { my $w = shift; halt($w) });
    $jump{go}->($out[0], $#last);
    each_of { trim($_) } @last;
    $self->$_() for qw(start check);
    &trim;
    return @{ $self->{all} }{@out};
}
sub trim { my $x = $_[0]; $x }
"##;
    let facts = [
        r#"["a",1,["$_"],["n","_"],0],["r",1,["c",0,0,[["c",1,0,[["n","$_"]]],["n","_"]]]]"#,
        r#"["a",4,["$_"],["n","rows"],0],["a",4,["$_"],["c",1,0,[["c",2,["n","$_"],[]],["n","rows"]]],0],["a",4,["out"],["c",0,0,[["c",3,0,[["n","$_.name"]]],["n","$_"]]],0]"#,
        r#"["a",6,["a"],["c",6,0,[["n","by"]]],0],["a",6,["b"],["n","a"],0],["a",6,["last"],["c",5,0,[["m",[["n","a"],["n","b"]]],["n","a"]]],0]"#,
        r#"["x",8,["c",9,["n","jump"],[["n","out"],["n","last"]]]]"#,
        r#"["trim",7,"a.pl:trim",null,0],["halt",7,null,null,0],["jump.go",8,null,null,0],["each_of",9,"a.pl:each_of",null,0],["trim",9,"a.pl:trim",null,0],["trim",11,"a.pl:trim",null,0]"#,
        r#"["x",10,["m",[["n","self"],["n","$_"]]]]"#,
        r#"["r",12,["n","self.all"]]"#,
    ];
    both("blocks", body, &facts, &[r#"["qw""#, r#"["cmp""#]);
}

#[test]
fn has_declares_package_accessors_and_preserves_builder_returns() {
    let body = r##"package Shop::Log;
sub new { bless {}, shift }
sub info { my ($self, $msg) = @_; $msg }
package Shop::App;
has 'name';
has count => 0;
has [qw(host port)];
has [qw(first second)] => sub { make_pair() };
has log => sub { Shop::Log->new };
has store => (is => 'ro', default => sub { Shop::Log->new });
sub run {
    my $self = shift;
    $self->host;
    $self->port;
    $self->name;
    $self->count;
    $self->log->info('hi');
}
sub make_pair { 1 }
"##;
    let facts = [
        r#""id":"a.pl:Shop.App.name","name":"name","owner":"Shop.App""#,
        r#""id":"a.pl:Shop.App.count","name":"count","owner":"Shop.App""#,
        r#""id":"a.pl:Shop.App.host","name":"host","owner":"Shop.App""#,
        r#""id":"a.pl:Shop.App.port","name":"port","owner":"Shop.App""#,
        r#""id":"a.pl:Shop.App.first","name":"first","owner":"Shop.App""#,
        r#""id":"a.pl:Shop.App.second","name":"second","owner":"Shop.App""#,
        r#""id":"a.pl:Shop.App.log","name":"log","owner":"Shop.App""#,
        r#""id":"a.pl:Shop.App.store","name":"store","owner":"Shop.App""#,
        r#"["self.host",13,"a.pl:Shop.App.host",null,0]"#,
        r#"["self.port",14,"a.pl:Shop.App.port",null,0]"#,
        r#"["self.name",15,"a.pl:Shop.App.name",null,0]"#,
        r#"["self.count",16,"a.pl:Shop.App.count",null,0]"#,
        r#"["self.log",17,"a.pl:Shop.App.log",null,0]"#,
        r#"[".info",17,"a.pl:Shop.Log.info",null,0]"#,
        r#"["make_pair",8,"a.pl:Shop.App.make_pair",null,0]"#,
        r#"["Shop.Log.new",9,"a.pl:Shop.Log.new",null,1]"#,
        r#"["Shop.Log.new",10,"a.pl:Shop.Log.new",null,1]"#,
        r#"{"symbol":"a.pl:Shop.App.log","events":[["r",9,["c",0,["n","Shop.Log"],[]]]],"calls":[["Shop.Log.new",9,"a.pl:Shop.Log.new",null,1]]}"#,
        r#"{"symbol":"a.pl:Shop.App.store","events":[["r",10,["c",0,["n","Shop.Log"],[]]]],"calls":[["Shop.Log.new",10,"a.pl:Shop.Log.new",null,1]]}"#,
    ];
    let absent = [r#"["has","#];
    both("has_accessors", body, &facts, &absent);

    let custom = r##"package Shop::CustomHas;
sub has { my ($self, $k) = @_; $k }
sub demo {
    has('ignored');
}
"##;
    both("custom_has", custom, &[r#"["has",4,"a.pl:Shop.CustomHas.has",null,0]"#], &[r#""id":"a.pl:Shop.CustomHas.ignored""#]);
}

#[test]
fn base_flag_inheritance_and_constructor_chains() {
    let body = r##"package My::Base;
sub new { bless {}, shift }
sub tap { shift }
package My::Child;
use My::Base -base;
sub ping { 1 }
sub clone { shift->new->ping }
sub make {
    my $self = shift->SUPER::new(@_);
    $self->tap;
}
package My::StrictOnly;
use My::Base -strict;
sub ok { 1 }
package main;
My::Child->new->ping;
"##;
    let facts = [
        r#""id":"a.pl:My.Child","name":"My.Child","owner":"","file":"a.pl","line":4,"end_line":11,"kind":"class","lang":"PL","params":[],"bases":["My.Base"]"#,
        r#"["self.new",7,"a.pl:My.Base.new",null,1]"#,
        r#"[".ping",7,"a.pl:My.Child.ping",null,0]"#,
        r#"["SUPER.new",9,"a.pl:My.Base.new",null,0]"#,
        r#"["self.tap",10,"a.pl:My.Base.tap",null,0]"#,
        r#"["My.Child.new",16,"a.pl:My.Base.new",null,1]"#,
        r#"[".ping",16,"a.pl:My.Child.ping",null,0]"#,
    ];
    let absent = [
        r#""id":"a.pl:My.StrictOnly","name":"My.StrictOnly","owner":"","file":"a.pl","line":12,"end_line":14,"kind":"class","lang":"PL","params":[],"bases":["My.Base"]"#,
    ];
    both("base_flag_and_chains", body, &facts, &absent);
}
