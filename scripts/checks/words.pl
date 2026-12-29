#!/usr/bin/perl
# words.pl <got> <expected>: prints "<word errors> <words expected>".
# Case, punctuation and invisible joiners are ignored.
use strict;
use warnings;
use utf8;
use Encode qw(decode);
use Unicode::Normalize qw(NFC);

sub words {
    my $s = NFC(lc decode('UTF-8', shift));
    $s =~ s/[\p{Cf}'\x{2019}]+//g;
    $s =~ s/[\p{P}\p{S}]+/ /g;
    return split ' ', $s;
}

die "usage: words.pl <got> <expected>\n" unless @ARGV == 2;
my @got  = words($ARGV[0]);
my @want = words($ARGV[1]);

# Edit distance over words.
my @row = (0 .. @got);
for my $i (1 .. @want) {
    my $diag = $row[0];
    $row[0] = $i;
    for my $j (1 .. @got) {
        my $best = $diag + ($want[$i - 1] eq $got[$j - 1] ? 0 : 1);
        $best = $row[$j] + 1     if $row[$j] + 1 < $best;
        $best = $row[$j - 1] + 1 if $row[$j - 1] + 1 < $best;
        $diag    = $row[$j];
        $row[$j] = $best;
    }
}
print "$row[-1] ", scalar(@want), "\n";
