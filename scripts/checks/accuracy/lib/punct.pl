#!/usr/bin/perl
# Faults in punctuation that word error rates cannot see.
#   punct.pl --self-test       the hand-worked cases below
#   punct.pl <outputs.tsv>     per language: texts, and how many have each fault (the file is eval --outputs)
use strict;
use warnings;
use utf8;
binmode STDOUT, ':encoding(UTF-8)';

my %family = ("'" => 0, "‘" => 0, "’" => 0, '"' => 1, '“' => 1, '”' => 1);
my $stop = qr/[.,?!;:।॥]/;

# (unpaired quote, doubled mark, space before a mark), each 0 or 1.
sub faults {
    my ($text) = @_;
    my @c = split //, $text;
    my @open = (0, 0, 0);
    my $unpaired = 0;
    for my $i (0 .. $#c) {
        my $mark = $c[$i];
        my $f = $mark eq '«' || $mark eq '»' ? 2 : $family{$mark};
        next unless defined $f;
        my $prev = $i > 0 ? $c[$i - 1] : ' ';
        my $next = $i < $#c ? $c[$i + 1] : ' ';
        next if $f == 0 && $prev =~ /[\p{Alnum}\p{M}]/ && $next =~ /\p{Alnum}/;    # don't
        my $opens = $mark eq '«' || ($mark ne '»' && $prev =~ /[\s(\[«“‘"']/ && $next =~ /\S/);
        if ($opens) { $open[$f]++ }
        elsif ($open[$f] > 0) { $open[$f]-- }
        elsif ($f == 0 && $prev =~ /[A-Za-z0-9\x{C0}-\x{24F}]/) { }                  # dogs', 5'
        elsif ($f == 1 && $prev =~ /[0-9]/) { }                                      # inches
        else { $unpaired = 1 }
    }
    $unpaired = 1 if grep { $_ > 0 } @open;
    my $bare = $text;
    $bare =~ s/\.\.\.|…//g;
    $bare =~ s/["'‘’“”«»]//g;
    $bare =~ s/\.,//g;    # U.S.,
    return ($unpaired, $bare =~ /$stop$stop/ ? 1 : 0, $text =~ /\s$stop(?!\p{Alnum})/ ? 1 : 0);
}

if (($ARGV[0] // '') eq '--self-test') {
    my @cases = (
        ["ఉన్నాయి.'", 1, 0, 0],            ["ఒప్పుకుంది.'.", 1, 1, 0],
        ["ఫ్యాన్'", 1, 0, 0],               ["he said 'no.'", 0, 0, 0],
        ["he said \"no\", then left.", 0, 0, 0], ["it's the dogs' bones", 0, 0, 0],
        ["5' 10\" tall", 0, 0, 0],          ["Фильм «Одиссея».", 0, 0, 0],
        ["an open « only", 1, 0, 0],        ["wait... what?", 0, 0, 0],
        ["the U.S., then.", 0, 0, 0],       ["really?.", 0, 1, 0],
        ["है।।", 0, 1, 0],                  ["a word , and", 0, 0, 1],
        ["वह गया ।", 0, 0, 1],              ["the .net site costs .5 percent", 0, 0, 0],
    );
    for my $case (@cases) {
        my ($text, @want) = @$case;
        my @got = faults($text);
        die "punct.pl: '$text' gave @got, not @want\n" unless "@got" eq "@want";
    }
    print scalar(@cases), " cases\n";
    exit 0;
}

open my $in, '<:encoding(UTF-8)', $ARGV[0] or die "punct.pl: cannot read the outputs\n";
my (%texts, %count);
<$in>;    # header
while (my $line = <$in>) {
    chomp $line;
    my (undef, $lang, undef, undef, $written) = split /\t/, $line, -1;
    my @got = faults($written // '');
    $texts{$lang}++;
    $count{$lang}[$_] += $got[$_] for 0 .. 2;
}
for my $lang (sort keys %texts) {
    print join(' ', $lang, $texts{$lang}, @{ $count{$lang} }), "\n";
}
