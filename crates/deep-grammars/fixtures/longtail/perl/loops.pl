#!/usr/bin/perl
use strict;

my @items = (1, 2, 3);

for my $item (@items) {
    print $item;
}

for $item (@items) {
    print $item;
}
